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

// These admitted FSL fixtures exercise request-level lookup work in this Kani layer.
#[cfg(test)]
#[allow(dead_code, clippy::duplicate_mod)]
#[path = "../../../../../tests/state_frame_support/model.rs"]
mod model;
#[cfg(test)]
#[allow(dead_code, clippy::duplicate_mod)]
#[path = "../../../../../tests/clause_admission_support/mod.rs"]
mod native_twin;

#[cfg(test)]
mod request_lookup_work {
    use std::cell::Cell;
    std::thread_local! {
        static VISITS: Cell<usize> = const { Cell::new(0) };
    }
    pub(super) fn source() {
        VISITS.with(|visits| {
            visits.set(visits.get() + 1);
        });
    }
    std::thread_local! {
        static CLAUSE_VIEWS: Cell<usize> = const { Cell::new(0) };
    }
    pub(super) fn clause_view() {
        CLAUSE_VIEWS.with(|views| views.set(views.get() + 1));
    }
    pub(super) fn take_clause_views() -> usize {
        CLAUSE_VIEWS.with(|views| views.replace(0))
    }
    pub(super) fn take() -> usize {
        VISITS.with(|visits| visits.replace(0))
    }
}

mod guard;

use super::clause::value;
use crate::kani::generate::graph::{
    GraphRefusal, LoweredGraph, graph_kind, lower_graph, refusal as graph_refusal,
    render_graph_with_context,
};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use ix_trace_rs::implements;
use filament_checked::model::capability::Capability;

use filament_contract_model::{
    compare_checked_node_ids, ApplicationOperator, CheckedNodeComparisonError, CheckedNodeId,
    CheckedNodeTag, CheckedOccurrence, CheckedPackageV2,
    CheckedReferenceTraversalError,
    CheckedSemanticNodeV2, CheckedSourceMapEntry, CheckedTerm, CheckedTraversalBudgetError,
    CheckedTraversalFootprint, ContractPackageV1, ContractSourceV1, StateClauseKind,
};

use fsl_package::{ObligationIdentity, ProofInputError, ProofJob};

use super::{
    checked_rule::{
        CheckedClauseInputs, CheckedInvariantInputs, CheckedRuleHarnessIndex, CheckedRuleInputs,
        CheckedRuleGenerationError, CheckedRuleKind, CheckedRuleRecord, CheckedStateConstraint,
        SelectedCheckedRule,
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
        ProofDependencyEdge, ProofDependencyKind, ProofDependencyRequest, ProofDependencyState,
        normalize_dependencies,
    },
    kani::generate::clause::{
        ClauseLoweringError, LoweredV2Clause, lower as lower_v2_clause,
        render_clause_with_context as render_v2_clause_with_context,
    },
    kani::generate::collection::{
        CollectionDomainRefusal, CollectionGraph, LoweredCollectionClaim,
        collection_symbols_conflict, lower_collection_claim, lower_collection_operation,
        preconditions_by_anchor, render_collection_operation_with_context,
        render_collection_with_context,
    },
    kani::generate::frame::{StateFrameRequest, generate_state_frame_role_with_context},
    kani::generate::outcome::{
        CollectionUnsupportedReason, InvalidObligationItem, InvariantConstraintSelectionReason,
        InvariantOperationLinkReason, KaniObligationError, KaniObligationOutcome,
        KaniObligationRequest, MAX_OBLIGATION_ITEMS, MAX_OBLIGATION_UNWIND, ObligationDisposition,
        ObligationItem, ObligationRecord, ObligationSubject, StateFrameRefusal, StateFrameRole,
        UnsupportedObligation, state_frame_disposition,
    },
    kani::abi::KaniUnwind,
    kani::generate::scalar::{
        LoweredScalarClaim, ScalarLoweringRefusal, derive_domain, lower_scalar_claim,
        render_scalar, scalar_stem, unsatisfiable,
    },
    kani::identity::{
        ObligationKind, ProofCeilings, ProofDependencySnapshot, StateFrameHarness,
        V2ClauseClaimField, V2ClauseObligationClaim,
    },
    kani::tractability::{GenerationOptions, IntegerRoute, TractabilityDecider, TractabilityTable},
    oracle::checked_graph::CheckedGraph,
    oracle::claim::{ClaimDisposition, ClaimMap, UpstreamBlocker},
    oracle::scalar::{
        ExactScalarClaim, ExactScalarRefusal, OperationProvenance, lower::operand_ranges,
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
    fn new(source: &'a CheckedPackageV2, package: &'a ContractPackageV1) -> Self {
        let graph = CheckedGraph::new(package);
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
        )
        .ok();
        let source_by_key = source_frame
            .as_ref()
            .map(|frame| {
                frame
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
                    .collect::<BTreeMap<_, _>>()
            })
            .unwrap_or_default();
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
        Self {
            source,
            package,
            graph,
            sources,
            represented_nodes,
            original_nodes,
        }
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
        context: &mut GenerationContext<'_>,
        index: usize,
    ) -> Result<Self, KaniObligationError> {
        let mut sources = BTreeMap::<_, Vec<_>>::new();
        for entry in package.source_map() {
            index_entry(context, index, "index Kani source occurrence", 2)?;
            #[cfg(test)]
            request_lookup_work::source();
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
        context: &mut GenerationContext<'_>,
        index: usize,
    ) -> Result<&ClauseGraphView<'a>, KaniObligationError> {
        if self.clause.is_none() {
            #[cfg(test)]
            request_lookup_work::clause_view();
            self.clause = Some(ClauseGraphView::try_new(self.package, || {
                index_entry(context, index, "index Kani clause node", 2)
            })?);
        }
        Ok(self.clause.as_ref().expect("clause view initialized"))
    }

    fn collection(
        &mut self,
        context: &mut GenerationContext<'_>,
        index: usize,
    ) -> Result<&CollectionGraph<'a>, KaniObligationError> {
        if self.collection.is_none() {
            self.collection = Some(CollectionGraph::try_new(self.package, |form| {
                index_entry(context, index, form, 1)
            })?);
        }
        Ok(self
            .collection
            .as_ref()
            .expect("collection view initialized"))
    }

    fn value_clause(
        &mut self,
        context: &mut GenerationContext<'_>,
        index: usize,
    ) -> Result<&value::PackageLookup<'a>, KaniObligationError> {
        if self.value_clause.is_none() {
            self.value_clause = Some(
                value::PackageLookup::new(self.package, context, index)
                    .map_err(KaniObligationError::Stopped)?,
            );
        }
        Ok(self
            .value_clause
            .as_ref()
            .expect("value-clause lookup initialized"))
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
    context: &mut GenerationContext<'_>,
    index: usize,
) -> Result<&'lookup mut CheckedLookup<'a>, KaniObligationError> {
    use std::collections::btree_map::Entry;
    Ok(match lookups.entry(std::ptr::from_ref(package)) {
        Entry::Occupied(entry) => entry.into_mut(),
        Entry::Vacant(entry) => entry.insert(CheckedLookup::new(package, context, index)?),
    })
}

fn index_entry(
    context: &mut GenerationContext<'_>,
    index: usize,
    form: &'static str,
    logical_units: u128,
) -> Result<(), KaniObligationError> {
    context
        .index_entry(
            index,
            form,
            CheckedTraversalFootprint {
                logical_units,
                owned_bytes: logical_units
                    * std::mem::size_of::<(&CheckedNodeId, &CheckedTerm)>() as u128,
            },
        )
        .map_err(KaniObligationError::Stopped)
}

// Admit the checked terms the family will read, including references owned by the
// package. The IR walker accounts for work and stack growth on the caller's ledger.
fn admit_rule_terms(
    context: &mut GenerationContext<'_>,
    index: usize,
    form: &'static str,
    package: &CheckedPackageV2,
    root: &CheckedNodeId,
) -> Result<(), KaniObligationError> {
    use filament_contract_model::{CheckedTraversalBudget, CheckedTraversalCharge};
    let locus = GenerationContext::locus(index, form);
    let mut pending = vec![root];
    let mut seen = BTreeSet::new();
    while let Some(node) = pending.pop() {
        context
            .charge(index, form)
            .map_err(KaniObligationError::Stopped)?;
        if !seen.insert(node) {
            continue;
        }
        let Some(term) = package.term(node) else {
            continue;
        };
        term.visit_reference_targets_with_budget(
            &mut context.traversal(),
            locus,
            |target, meter| {
                meter.charge(CheckedTraversalCharge::Storage {
                    footprint: CheckedTraversalFootprint {
                        logical_units: 1,
                        owned_bytes: std::mem::size_of::<&CheckedNodeId>() as u128,
                    },
                    locus,
                })?;
                pending.push(target);
                Ok(())
            },
        )
        .map_err(|error| match error {
            CheckedReferenceTraversalError::Budget(stop) => KaniObligationError::Stopped(stop),
            CheckedReferenceTraversalError::Allocation { requested } => {
                KaniObligationError::CheckedSelectionAllocation { requested }
            }
        })?;
    }
    Ok(())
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
    ) -> &ContractLookup<'a> {
        self.contract
            .entry((std::ptr::from_ref(source), std::ptr::from_ref(package)))
            .or_insert_with(|| ContractLookup::new(source, package))
    }
}

/// Negotiates every item and, when no item is invalid, emits one harness per supported item.
// Implements: FR-015
pub fn negotiate_kani_obligations(
    context: &mut GenerationContext<'_>,
    request: &KaniObligationRequest<'_>,
) -> Result<KaniObligationOutcome, KaniObligationError> {
    negotiate_integer_policy(
        context,
        request,
        IntegerRoute::General,
        &TractabilityTable::empty(),
    )
}

/// Select and prepare the one checked rule FSL admitted for this request.
///
/// The caller supplies only FSL's borrowed job, the captured implementation owner, and the
/// original generation policy. Codegen resolves the exact occurrence in the admitted owner
/// closure. Other capabilities and rule forms enter ordinary negotiation as a named checked-rule
/// refusal; this initial slice lowers operation preconditions and postconditions.
pub fn generate_checked_rule(
    context: &mut GenerationContext<'_>,
    job: &ProofJob<'_>,
    user: Option<&Arc<filament_codegen_user_source::UserSourceSnapshot>>,
    ceilings: ProofCeilings,
    unwind: KaniUnwind,
) -> Result<KaniObligationOutcome, CheckedRuleGenerationError> {
    let selected = select_job_rule(context, job)?;
    let kind = if job.kind() == Capability::OperationContract {
        selected
            .package
            .term(&selected.occurrence.node_id)
            .and_then(|term| match term {
                CheckedTerm::Application { operation, .. } => {
                    operation.state_clause_kind().ok().flatten()
                }
                _ => None,
            })
    } else {
        None
    };
    if kind == Some(StateClauseKind::Invariant) {
        return generate_checked_invariant(context, job, &selected, user, ceilings, unwind);
    }
    let Some(kind @ (StateClauseKind::Precondition | StateClauseKind::Postcondition)) = kind else {
        return negotiate_named_checked_refusal(context, &selected, ceilings, unwind);
    };

    let entry_use = match kind {
        StateClauseKind::Precondition => super::entry_values::EntryUseKind::Precondition,
        StateClauseKind::Postcondition => super::entry_values::EntryUseKind::Postcondition,
        _ => unreachable!("the selected clause kind was narrowed above"),
    };
    admit_rule_terms(
        context,
        0,
        "admit checked proof-job clause terms",
        selected.package,
        &selected.occurrence.node_id,
    )?;
    let (codegen_entries, mut projection_mismatch) = match super::entry_values::read_codegen_entries(
        context,
        0,
        job,
        selected.package,
        &selected.occurrence,
        entry_use,
    ) {
        Ok(entries) => (entries, None),
        Err(super::entry_values::EntryValueCheckError::Stopped(stop)) => {
            return Err(CheckedRuleGenerationError::Stopped(stop));
        }
        Err(super::entry_values::EntryValueCheckError::Difference(mismatch)) => {
            // Preserve the selected FSL claim and Codegen's typed-reader refusal as a
            // per-item disposition rather than converting it into a request-level error.
            (Vec::new(), Some(mismatch))
        }
    };
    if projection_mismatch.is_none() {
        projection_mismatch = match super::entry_values::compare_entry_values(
            context,
            0,
            job,
            entry_use,
            &codegen_entries,
        ) {
            Ok(()) => None,
            Err(super::entry_values::EntryValueCheckError::Stopped(stop)) => {
                return Err(CheckedRuleGenerationError::Stopped(stop));
            }
            Err(super::entry_values::EntryValueCheckError::Difference(mismatch)) => Some(mismatch),
        };
    }

    let link = if kind == StateClauseKind::Postcondition {
        match super::rule_function::proof_job_link(job, user.map(Arc::as_ref), true) {
            Ok(link) => link,
            Err(super::rule_function::ProofJobLinkError::MissingBinding
            | super::rule_function::ProofJobLinkError::MissingUserSource) => {
                return Err(CheckedRuleGenerationError::MissingUserBinding {
                    occurrence: selected.occurrence.clone(),
                });
            }
            Err(super::rule_function::ProofJobLinkError::UnsupportedBindingForm) => {
                return Err(CheckedRuleGenerationError::UnsupportedBindingForm {
                    occurrence: selected.occurrence.clone(),
                });
            }
        }
    } else {
        None
    };
    let rule = SelectedCheckedRule {
        package: selected.package,
        occurrence: &selected.occurrence,
        name: &selected.name,
        kind: CheckedRuleKind::Condition,
    };
    let claim = V2ClauseObligationClaim {
        obligation: job.obligation(),
        occurrence: &selected.occurrence,
        entries: job.entries(),
    };
    let item = rule.with_inputs(CheckedRuleInputs::ProofJobCondition {
        claim: &claim,
        link,
        mismatch: projection_mismatch,
    });
    let items = [item];
    let request = KaniObligationRequest {
        ceilings,
        items: &items,
        unwind,
    };
    negotiate_kani_obligations(context, &request).map_err(Into::into)
}

fn generate_checked_invariant(
    context: &mut GenerationContext<'_>,
    job: &ProofJob<'_>,
    selected: &SelectedJobRule<'_>,
    user: Option<&Arc<filament_codegen_user_source::UserSourceSnapshot>>,
    ceilings: ProofCeilings,
    unwind: KaniUnwind,
) -> Result<KaniObligationOutcome, CheckedRuleGenerationError> {
    use crate::core::ir::checked_term::{application, reference};
    let request_index = 0;
    admit_rule_terms(
        context,
        request_index,
        "admit checked invariant terms",
        selected.package,
        &selected.occurrence.node_id,
    )?;
    let mismatch = |difference, fsl_projection: String, codegen_projection: String| {
        super::EntryValueMismatch {
            difference,
            fsl_projection,
            codegen_projection,
        }
    };
    let context_node = selected
        .package
        .term(&selected.occurrence.node_id)
        .and_then(|term| {
            application(
                term,
                ApplicationOperator::StateClause,
                "filament.op.state.clause",
            )
        })
        .and_then(|arguments| arguments.get(1))
        .and_then(reference)
        .cloned();
    let Some(context_node) = context_node else {
        return negotiate_named_checked_refusal(context, selected, ceilings, unwind);
    };
    let operations = match context.model_operations(request_index, selected.package, &context_node) {
        Err(stop) => return Err(stop.into()),
        Ok(Err(_)) => {
            let entries = job.entries().preservation();
            let mismatch = mismatch(
                super::EntryValueDifference::Declaration,
                format!("{} invariant preservation operation groups", entries.len()),
                format!("Codegen operation census refused for {context_node:?}"),
            );
            (None, Some(mismatch))
        }
        Ok(Ok(operations)) => (Some(operations), None),
    };
    let mut projection_mismatch = operations.1;
    if let Some(operations) = operations.0.as_ref() {
        match super::entry_values::compare_preservation_entries(
            context,
            request_index,
            job,
            selected.package,
            &context_node,
            operations,
        ) {
            Ok(()) => {}
            Err(super::entry_values::EntryValueCheckError::Stopped(stop)) => {
                return Err(stop.into());
            }
            Err(super::entry_values::EntryValueCheckError::Difference(difference)) => {
                projection_mismatch = Some(difference);
            }
        }
    }
    if projection_mismatch.is_none() {
        let codegen_entries = match super::entry_values::read_codegen_entries(
            context,
            request_index,
            job,
            selected.package,
            &selected.occurrence,
            super::entry_values::EntryUseKind::Invariant,
        ) {
            Ok(entries) => entries,
            Err(super::entry_values::EntryValueCheckError::Stopped(stop)) => {
                return Err(stop.into());
            }
            Err(super::entry_values::EntryValueCheckError::Difference(difference)) => {
                projection_mismatch = Some(difference);
                Vec::new()
            }
        };
        if projection_mismatch.is_none() {
            match super::entry_values::compare_entry_values(
                context,
                request_index,
                job,
                super::entry_values::EntryUseKind::Invariant,
                &codegen_entries,
            ) {
                Ok(()) => {}
                Err(super::entry_values::EntryValueCheckError::Stopped(stop)) => {
                    return Err(stop.into());
                }
                Err(super::entry_values::EntryValueCheckError::Difference(difference)) => {
                    projection_mismatch = Some(difference);
                }
            }
        }
    }
    let user = user.ok_or_else(|| CheckedRuleGenerationError::MissingUserBinding {
        occurrence: selected.occurrence.clone(),
    })?;
    let preservation = super::rule_function::proof_job_preservation_links(job)
        .map_err(|_| CheckedRuleGenerationError::UnsupportedBindingForm {
            occurrence: selected.occurrence.clone(),
        })?;
    let operation_links = operations
        .0
        .as_ref()
        .map(|operations| {
            preservation
                .iter()
                .zip(operations.operations())
                .map(|(entry, _operation)| super::checked_rule::CheckedInvariantOperationLink {
                    operation: &entry.operation_node,
                    link: super::rule_function::RuleFunctionLink::Preservation {
                        entry,
                        user_crate: user.directory(),
                    },
                })
                .collect::<Vec<_>>()
        })
        .unwrap_or_default();
    let constraint = match select_job_constraint(context, job)? {
        Some(constraint) => Some(constraint),
        None => None,
    };
    let claim = V2ClauseObligationClaim {
        obligation: job.obligation(),
        occurrence: &selected.occurrence,
        entries: job.entries(),
    };
    let rule = SelectedCheckedRule {
        package: selected.package,
        occurrence: &selected.occurrence,
        name: &selected.name,
        kind: CheckedRuleKind::Invariant,
    };
    let item = rule.with_inputs(CheckedRuleInputs::Invariant(CheckedInvariantInputs {
        claim: &claim,
        operations: &operation_links,
        constraint,
        dependencies: None,
        mismatch: projection_mismatch,
    }));
    let items = [item];
    let request = KaniObligationRequest {
        ceilings,
        items: &items,
        unwind,
    };
    negotiate_kani_obligations(context, &request).map_err(Into::into)
}

struct SelectedJobRule<'a> {
    package: &'a CheckedPackageV2,
    occurrence: RequirementOccurrence,
    name: String,
}

fn select_job_rule<'a>(
    context: &mut GenerationContext<'_>,
    job: &'a ProofJob<'a>,
) -> Result<SelectedJobRule<'a>, CheckedRuleGenerationError> {
    let request_index = 0;
    let form = "resolve checked proof-job occurrence";
    let node_key = job.claim().node();
    let role = job.claim().origin().role().as_str();
    let ordinal = job.claim().origin().ordinal();
    let mut selected = None;
    for package in std::iter::once(job.package()).chain(job.dependencies()) {
        context.work(request_index, form, 1)?;
        for node in &package.resolved_graph().nodes {
            context.work(request_index, form, 1)?;
            let key = package
                .structural_key(&node.node_id)
                .and_then(|id| fsl_package::wire_id::structural_key(id).ok());
            if key.as_ref() != Some(node_key) {
                continue;
            }
            let mut matched_occurrence = None;
            for occurrence in &node.occurrences {
                context.work(request_index, form, 1)?;
                if occurrence.role.as_wire() == role && occurrence.ordinal == ordinal {
                    if matched_occurrence.replace(occurrence.clone()).is_some() {
                        return Err(ProofInputError::ProjectionUnavailable(job.claim().clone()).into());
                    }
                }
            }
            let Some(occurrence) = matched_occurrence else {
                continue;
            };
            let mut source_occurrences = 0usize;
            for source in package.source_map() {
                context.work(request_index, form, 1)?;
                if source.node_id == node.node_id
                    && source.role.as_wire() == role
                    && source.ordinal == ordinal
                {
                    source_occurrences = source_occurrences.saturating_add(1);
                }
            }
            if source_occurrences != 1 || selected.is_some() {
                return Err(ProofInputError::ProjectionUnavailable(job.claim().clone()).into());
            }
            let name = node
                .declaration
                .as_ref()
                .and_then(|declaration| declaration.qualified_name.last())
                .map(|name| name.to_string())
                .unwrap_or_else(|| format!("{}#{}", node.node_id.package, node.node_id.ordinal));
            selected = Some(SelectedJobRule {
                package,
                occurrence: RequirementOccurrence {
                    node_id: node.node_id.clone(),
                    role: occurrence.role,
                    ordinal: occurrence.ordinal,
                },
                name,
            });
        }
    }
    selected.ok_or_else(|| ProofInputError::ProjectionUnavailable(job.claim().clone()).into())
}

fn select_job_constraint<'a>(
    context: &mut GenerationContext<'_>,
    job: &'a ProofJob<'a>,
) -> Result<Option<CheckedStateConstraint<'a>>, CheckedRuleGenerationError> {
    let Some(key) = job.constraint() else {
        return Ok(None);
    };
    let node_key = key.node();
    let role = key.origin().role().as_str();
    let ordinal = key.origin().ordinal();
    let mut selected = None;
    for package in std::iter::once(job.package()).chain(job.dependencies()) {
        context.work(0, "resolve proof-job state constraint owner", 1)?;
        for node in &package.resolved_graph().nodes {
            context.work(0, "resolve proof-job state constraint node", 1)?;
            if package
                .structural_key(&node.node_id)
                .and_then(|id| fsl_package::wire_id::structural_key(id).ok())
                .as_ref()
                != Some(node_key)
            {
                continue;
            }
            for occurrence in &node.occurrences {
                context.work(0, "resolve proof-job state constraint occurrence", 1)?;
                if occurrence.role.as_wire() != role || occurrence.ordinal != ordinal {
                    continue;
                }
                let mut sources = 0usize;
                for source in package.source_map() {
                    context.work(0, "verify proof-job constraint source occurrence", 1)?;
                    if source.node_id == node.node_id
                        && source.role.as_wire() == role
                        && source.ordinal == ordinal
                    {
                        sources += 1;
                    }
                }
                if sources != 1 || selected.is_some() || !std::ptr::eq(package, job.package()) {
                    return Err(ProofInputError::ProjectionUnavailable(key.clone()).into());
                }
                selected = Some(CheckedStateConstraint {
                    node: &node.node_id,
                    occurrence,
                });
            }
        }
    }
    selected
        .map(Some)
        .ok_or_else(|| ProofInputError::ProjectionUnavailable(key.clone()).into())
}

fn negotiate_named_checked_refusal(
    context: &mut GenerationContext<'_>,
    selected: &SelectedJobRule<'_>,
    ceilings: ProofCeilings,
    unwind: KaniUnwind,
) -> Result<KaniObligationOutcome, CheckedRuleGenerationError> {
    let rule = SelectedCheckedRule {
        package: selected.package,
        occurrence: &selected.occurrence,
        name: &selected.name,
        kind: CheckedRuleKind::Unsupported,
    };
    let items = [ObligationItem::CheckedRule(rule)];
    let request = KaniObligationRequest {
        ceilings,
        items: &items,
        unwind,
    };
    negotiate_kani_obligations(context, &request).map_err(Into::into)
}

/// [`negotiate_kani_obligations`] or [`negotiate_kani_native_obligations`] (per `route`) with the generation request's options: the measured table
/// named by `tractability_table` decides which V2 clauses are refused as not tractable
/// (FR-056). A named table that does not load fails the request and generates nothing.
// Implements: FR-056
pub fn negotiate_kani_obligations_with_options(
    context: &mut GenerationContext<'_>,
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
    context: &mut GenerationContext<'_>,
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
    context: &mut GenerationContext<'_>,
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
    context: &mut GenerationContext<'_>,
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
                .charge(index, "classify Kani obligation")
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
                if let Err(reason) = lowered.select_native_integer(view) {
                    state.outcome = Outcome::Unsupported(reason);
                }
            }
        }
    }
    reject_duplicates_and_mixtures(&mut states);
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
            .charge(index, "settle Kani obligation")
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
                        if let ObligationItem::ScalarClaim { source, .. } = &request.items[index] {
                            let authority = scalar_source_authorities
                                .entry(std::ptr::from_ref(*source))
                                .or_insert_with(|| std::sync::Arc::new((*source).clone()));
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
                outcome @ (Outcome::LoweredV2Clause(_) | Outcome::LoweredValueClause(_)) => {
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
            checked_rule: checked_rule_record(&request.items[index], checked_harness),
            disposition,
        });
    }
    context
        .work(request.items.len() - 1, "finish Kani generation", 0)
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
    item: &ObligationItem<'_>,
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
    match item {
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
    context: &mut GenerationContext<'_>,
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
            .work(
                index,
                "read Kani sibling preconditions",
                package.resolved_graph().nodes.len() as u128,
            )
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
    ProofJobClause {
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
        context: &mut GenerationContext<'_>,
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
            | Self::StateFrame(_)
            | Self::RequiresBound(_)
            | Self::Unsupported(_) => false,
        }
    }

    fn disposition_without_harness(
        self,
        context: &mut GenerationContext<'_>,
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
            outcome @ (Self::LoweredV2Clause(_) | Self::LoweredValueClause(_)) => {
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
    context: &mut GenerationContext<'_>,
    index: usize,
) -> Result<ItemState, KaniObligationError> {
    let native = route == IntegerRoute::Native;
    let KaniObligationRequest {
        ceilings, unwind, ..
    } = *request;
    Ok(match item {
        ObligationItem::CheckedRule(rule) => return Ok(refuse_checked_rule(*rule)),
        ObligationItem::BoundCheckedRule { rule, inputs } => {
            return dispatch_checked_rule(
                *rule,
                inputs.clone(),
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
                context.budget,
                context.cancel,
            ) {
                Ok(lowered) => (
                    Some(ItemIdentity::ConstrainedMethod {
                        module_symbol: lowered.identity.module_symbol.clone(),
                    }),
                    Outcome::LoweredConstrained(Box::new(lowered)),
                ),
                Err(reason) => {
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
            let lookup = scalar_lookups
                .entry((std::ptr::from_ref(*source), std::ptr::from_ref(*package)))
                .or_insert_with(|| ContractLookup::new(source, package));
            classify_node(
                package,
                lookup,
                claim_map,
                node_id,
                *claim_index,
                result_selection,
                path_condition,
                *requirement_occurrence,
            )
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
                link: *link,
                unwind,
            },
            *role,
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
    context: &mut GenerationContext<'_>,
    index: usize,
) -> Result<ItemState, KaniObligationError> {
    let state = match (rule.kind, &inputs) {
        (
            CheckedRuleKind::ValueClause,
            CheckedRuleInputs::ValueClause {
                declaration,
                obligation,
            },
        ) => {
            return classify_checked_value_clause(
                rule,
                declaration,
                obligation,
                checked_lookups,
                decider,
                context,
                index,
            );
        }
        (CheckedRuleKind::Unsupported, _) => {
            return Ok(refuse_checked_rule(rule));
        }
        (
            CheckedRuleKind::Condition,
            CheckedRuleInputs::ProofJobCondition {
                mismatch: Some(mismatch),
                ..
            },
        ) => return Ok(refuse_proof_entry_projection(rule, mismatch.clone())),
        (
            CheckedRuleKind::Invariant,
            CheckedRuleInputs::Invariant(CheckedInvariantInputs {
                mismatch: Some(mismatch),
                ..
            }),
        ) => return Ok(refuse_proof_entry_projection(rule, mismatch.clone())),
        (CheckedRuleKind::Invariant, CheckedRuleInputs::Invariant(_))
        | (CheckedRuleKind::Condition, CheckedRuleInputs::Condition(_))
        | (CheckedRuleKind::Condition, CheckedRuleInputs::ProofJobCondition { .. })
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

fn refuse_proof_entry_projection(
    rule: SelectedCheckedRule<'_>,
    mismatch: super::EntryValueMismatch,
) -> ItemState {
    let package = ContractSourceV1 {
        name: rule.package.name().into(),
        lock: rule.package.lock().clone(),
    };
    ItemState {
        kind: rule.package.term(&rule.occurrence.node_id).and_then(|term| match term {
            CheckedTerm::Application { operation, .. } => match operation.state_clause_kind().ok().flatten() {
                Some(StateClauseKind::Precondition) => Some(ObligationKind::Precondition),
                Some(StateClauseKind::Postcondition) => Some(ObligationKind::Postcondition),
                Some(StateClauseKind::Invariant) => Some(ObligationKind::Invariant),
                _ => None,
            },
            _ => None,
        }),
        subject: ObligationSubject::CheckedNode {
            node_id: rule.occurrence.node_id.clone(),
            source_map: Vec::new(),
        },
        identity: Some(ItemIdentity::ProofJobClause {
            package,
            occurrence: rule.occurrence.clone(),
            selected_constraint: None,
        }),
        outcome: Outcome::Unsupported(UnsupportedObligation::ProofEntryProjectionMismatch {
            difference: mismatch.difference,
            fsl_projection: mismatch.fsl_projection,
            codegen_projection: mismatch.codegen_projection,
        }),
    }
}

fn checked_rule_source<'a>(
    rule: SelectedCheckedRule<'a>,
    context: &mut GenerationContext<'_>,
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
    lookups: &mut CheckedLookups<'a>,
    decider: &dyn TractabilityDecider,
    context: &mut GenerationContext<'_>,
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
    let node = rule
        .package
        .structural_key(root)
        .and_then(|id| fsl_package::wire_id::structural_key(id).ok());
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
    state.outcome = match value::lower(lookup, source, declaration, decider, context, index)? {
        Ok(plan) => match plan.bind(rule.occurrence, package.clone(), obligation) {
            Ok(lowered) => Outcome::LoweredValueClause(Box::new(lowered)),
            Err(refusal) => Outcome::Unsupported(refusal),
        },
        Err(value::ValueClauseRefusal::Invalid(refusal)) => Outcome::Invalid(refusal),
        Err(value::ValueClauseRefusal::Unsupported(refusal)) => Outcome::Unsupported(refusal),
    };
    state.identity = Some(ItemIdentity::ProofJobClause {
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
    context: &mut GenerationContext<'_>,
    index: usize,
) -> Result<ItemState, KaniObligationError> {
    let clause = &rule.occurrence.node_id;
    let operation = match &inputs {
        CheckedRuleInputs::ValueClause { .. } => return Ok(refuse_checked_rule(rule)),
        CheckedRuleInputs::Condition(_) | CheckedRuleInputs::ProofJobCondition { .. } => {
            "lower checked Kani condition"
        }
        CheckedRuleInputs::Invariant(_) => "lower checked Kani invariant",
        CheckedRuleInputs::Frame { .. } => "lower checked Kani frame",
        CheckedRuleInputs::Record(_) => "lower checked Kani record",
        CheckedRuleInputs::Collection { .. } | CheckedRuleInputs::CollectionOperation(_) => {
            "lower checked Kani collection"
        }
        CheckedRuleInputs::Graph { .. } => "lower checked Kani graph",
    };
    context
        .charge(index, operation)
        .map_err(KaniObligationError::Stopped)?;
    let mut lower_clause =
        |lookup: &mut CheckedLookup<'a>, inputs: CheckedClauseInputs<'a>, generator| {
            if inputs.claim.occurrence != rule.occurrence {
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
        CheckedRuleInputs::ProofJobCondition { claim, link, .. } => lower_clause(
            lookup,
            CheckedClauseInputs {
                claim,
                link,
                dependencies: None,
            },
            ClauseGenerator::Condition,
        ),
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
            let Some(bound) = link.bound_item() else {
                let mut state = refuse_checked_rule(rule);
                state.outcome = Outcome::Unsupported(UnsupportedObligation::RuleFunction {
                    source: super::rule_function::link_error(
                        filament_codegen_rule_function::ResolveCode::WrongSelection,
                        rule.name,
                    ),
                });
                return Ok(state);
            };
            let origin = bound.item.origin();
            let node = rule
                .package
                .structural_key(clause)
                .and_then(|id| fsl_package::wire_id::structural_key(id).ok());
            if node.as_ref() != Some(obligation.node())
                || node.as_ref() != Some(bound.item.node())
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
    context: &mut GenerationContext<'_>,
    index: usize,
) -> Result<ItemState, KaniObligationError> {
    let clause = &rule.occurrence.node_id;
    let selected_identity = inputs
        .constraint
        .map(|selected| (selected.node.clone(), selected.occurrence.clone()));
    if inputs.claim.occurrence != rule.occurrence {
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
    let census = context
        .model_operations(index, rule.package, context_node)
        .map_err(KaniObligationError::Stopped)?;
    let census = match census {
        Ok(census) => census,
        Err(_) => return Ok(refuse_checked_rule(rule)),
    };
    let mut by_name = BTreeMap::new();
    for entry in inputs.operations {
        context
            .charge(index, "join Kani invariant operation link")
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
            || !entry
                .link
                .operation_package_matches(rule.package, entry.operation)
            || !entry
                .link
                .operation_context_matches(rule.package, context_node)
        {
            return Ok(refuse_invariant_operation_link(
                rule,
                name,
                selected_identity.clone(),
                InvariantOperationLinkReason::Foreign,
            ));
        }
        if !entry
            .link
            .operation_frame_matches(rule.package, entry.operation)
        {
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
    if let Some(ItemIdentity::ProofJobClause {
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
        if let Err(reason) = base.select_native_integer(view) {
            state.outcome = Outcome::Unsupported(reason);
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
                proof.module_symbol = format!("{module_base}_op_{position}");
                // The selected constraint digest is already part of the module identity. Keep
                // the inner harness name short so Kani's generated function-contract filenames
                // remain within filesystem component limits.
                proof.harness_symbol = format!("preserve_operation_{position}");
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
    context: &mut GenerationContext<'_>,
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
            .charge(index, form)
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
        identity: Some(ItemIdentity::ProofJobClause {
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
        identity: Some(ItemIdentity::ProofJobClause {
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
    // Keep enough digest bits for a stable generated symbol without making Kani's composed
    // harness/contract function names exceed filesystem filename limits. The full constraint
    // identity remains in the obligation record.
    Ok(digest
        .iter()
        .take(16)
        .map(|byte| format!("{byte:02x}"))
        .collect())
}

fn checked_occurrence_source<'a>(
    package: &'a CheckedPackageV2,
    node_id: &CheckedNodeId,
    occurrence: &CheckedOccurrence,
    context: &mut GenerationContext<'_>,
    index: usize,
) -> Result<Option<&'a CheckedSourceMapEntry>, KaniObligationError> {
    let form = "select checked source occurrence";
    let locus = GenerationContext::locus(index, form);
    for source in package.source_map() {
        context
            .charge(index, form)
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
    context: &mut GenerationContext<'_>,
    index: usize,
) -> Result<ItemState, KaniObligationError> {
    let package = lookup.package;
    let CheckedClauseInputs {
        claim,
        link,
        dependencies,
    } = inputs;
    let view = lookup.clause(context, index)?;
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
            Some(_)
                if package
                    .structural_key(clause)
                    .and_then(|id| fsl_package::wire_id::structural_key(id).ok())
                    .as_ref()
                    != Some(claim.obligation.node()) =>
            {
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
                    match lower_collection_operation(
                        lookup.collection(context, index)?,
                        clause,
                        claim,
                    ) {
                        Ok(lowered) => Outcome::LoweredCollectionOperation(Box::new(lowered)),
                        Err(refusal) => collection_domain_refusal(clause, refusal, None),
                    }
                }
                ClauseGenerator::Condition | ClauseGenerator::Record => {
                    let lowered =
                        lower_v2_clause(view, clause, kind, claim, route, decider, context, index);
                    let lowered = match lowered {
                        Err(ClauseLoweringError::Stopped(stop)) => {
                            return Err(KaniObligationError::Stopped(stop));
                        }
                        result => result,
                    };
                    context
                        .work(index, "lower Kani clause", 0)
                        .map_err(KaniObligationError::Stopped)?;
                    match lowered {
                        Ok(lowered) => Outcome::LoweredV2Clause(Box::new(lowered)),
                        Err(ClauseLoweringError::RequiresBound(unbounded_type)) => {
                            Outcome::RequiresBound(unbounded_type)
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
                let mut occurrence_selected = false;
                for entry in lookup.occurrences(clause).iter() {
                    context
                        .work(index, "verify selected proof-job occurrence", 1)
                        .map_err(KaniObligationError::Stopped)?;
                    occurrence_selected |=
                        entry.node_id == claim.occurrence.node_id
                            && entry.role == claim.occurrence.role
                            && entry.ordinal == claim.occurrence.ordinal;
                }
                let mismatch = if !occurrence_selected {
                    Some(V2ClauseClaimField::Occurrence)
                } else {
                    match kind {
                        None => None,
                        Some(kind) => match super::entry_values::compare_local_selection(
                            context,
                            index,
                            claim.entries,
                            kind,
                            &selection,
                        ) {
                            Ok(mismatch) => mismatch,
                            Err(super::entry_values::EntryValueCheckError::Stopped(stop)) => {
                                return Err(KaniObligationError::Stopped(stop));
                            }
                            Err(super::entry_values::EntryValueCheckError::Difference(mismatch)) => {
                                Some(match mismatch.difference {
                                    super::EntryValueDifference::ParameterPosition
                                    | super::EntryValueDifference::Domain
                                    | super::EntryValueDifference::Read
                                    | super::EntryValueDifference::Draw => {
                                        V2ClauseClaimField::Parameters
                                    }
                                    _ => V2ClauseClaimField::StateReads,
                                })
                            }
                        },
                    }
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
    match &mut outcome {
        Outcome::LoweredV2Clause(lowered) => {
            lowered.link_refusal = lowered
                .bind_link_with_budget(package, claim, link, context.budget, context.cancel)
                .err();
        }
        Outcome::LoweredCollectionOperation(lowered) => {
            if let Err(refusal) =
                lowered.bind_link(package, claim, link, context.budget, context.cancel)
            {
                lowered.retain_link_refusal(refusal);
            }
        }
        _ => {}
    }
    Ok(ItemState {
        kind,
        subject: ObligationSubject::CheckedNode {
            node_id: clause.clone(),
            source_map: lookup.occurrences(clause),
        },
        identity: Some(ItemIdentity::ProofJobClause {
            package: ContractSourceV1 {
                name: package.name().into(),
                lock: package.lock().clone(),
            },
            occurrence: claim.occurrence.clone(),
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
    context: &mut GenerationContext<'_>,
    index: usize,
) -> Result<ItemState, KaniObligationError> {
    let package = lookup.package;
    let graph = lookup.collection(context, index)?;
    admit_rule_terms(context, index, "traverse Kani collection", package, node_id)?;
    let outcome = match lower_collection_claim(graph, function_id, node_id) {
        Ok(lowered) => Outcome::LoweredCollection(Box::new(lowered)),
        Err(refusal) => collection_domain_refusal(node_id, refusal, None),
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
    context: &mut GenerationContext<'_>,
    index: usize,
) -> Result<ItemState, KaniObligationError> {
    let package = lookup.package;
    admit_rule_terms(context, index, "traverse Kani graph", package, clause)?;
    let outcome = match lower_graph(package, clause, occurrence, path, |form| {
        context.charge(index, form)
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
    context: &mut GenerationContext<'_>,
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
) -> ItemState {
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
            Some(claim) => match classify_claim(lookup, claim, path_condition) {
                Outcome::LoweredScalar(lowered) => Outcome::LoweredScalar(Box::new(
                    lowered.with_requirement_occurrence(requirement_occurrence),
                )),
                other => other,
            },
        }
    };
    let outcome = refuse_unknown_node_kind(graph_node, kind, outcome);
    ItemState {
        kind,
        subject,
        identity,
        outcome,
    }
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
) -> ScalarFormAssessment {
    if contract.wire().package.source.name.as_ref() != package.name()
        || contract.wire().package.source.lock != *package.lock()
    {
        return ScalarFormAssessment::Invalid(InvalidObligationItem::ScalarSourceMismatch);
    }
    let items = match crate::core::contract_package::PackageItems::new(package, contract, positions)
    {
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
    ) {
        Ok(claim) => classify_claim(lookups.contract(package, contract), &claim, &[]),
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
    context: &mut GenerationContext<'_>,
    index: usize,
) -> Result<ScalarFormAssessment, CheckedTraversalBudgetError> {
    use std::collections::btree_map::Entry;
    context.charge(index, "classify Kani value-clause form")?;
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
) -> Outcome {
    let graph = |id: &CheckedNodeId| lookup.source_node(id);
    match &claim.result {
        ClaimDisposition::Generated(generated) => {
            let mut derived = Vec::new();
            let bound_ids = generated
                .checked_bounds
                .iter()
                .chain(&generated.bounds)
                .collect::<BTreeSet<_>>();
            for bound in bound_ids.into_iter().filter_map(graph) {
                let term = lookup.graph.term(&bound.node_id);
                let mut domain = derive_domain(bound, term);
                let Some(original_bound) = lookup.original_node(&bound.node_id) else {
                    return Outcome::Invalid(InvalidObligationItem::UnknownNode);
                };
                match &mut domain {
                    super::outcome::DerivedDomain::IntegerRange { bound, .. }
                    | super::outcome::DerivedDomain::NotSymbolic { bound, .. } => {
                        *bound = original_bound.clone()
                    }
                }
                if let Some((lower, upper)) = unsatisfiable(bound, term) {
                    return Outcome::Unsupported(UnsupportedObligation::UnsatisfiableBound {
                        bound: original_bound.clone(),
                        form: bound.semantic_form.to_string(),
                        lower,
                        upper,
                    });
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
                        return Outcome::Invalid(InvalidObligationItem::UnknownNode);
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
                                    return Outcome::Invalid(InvalidObligationItem::UnknownNode);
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
                    let guards = guard::resolve_guards(lookup, path_condition, &operand_targets);
                    let lowering =
                        lower_scalar_claim(claim, generated, &derived, &operand_ranges, &guards);
                    match lowering {
                        Ok(lowered) => Outcome::LoweredScalar(Box::new(lowered)),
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
                match graph(bound).and_then(|node| {
                    unsatisfiable(node, lookup.graph.term(&node.node_id)).map(|pair| (node, pair))
                }) {
                    Some((node, (lower, upper))) => {
                        Outcome::Unsupported(UnsupportedObligation::UnsatisfiableBound {
                            bound: bound.clone(),
                            form: node.semantic_form.to_string(),
                            lower,
                            upper,
                        })
                    }
                    None => Outcome::Unsupported(UnsupportedObligation::OracleRefused {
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
            | ExactScalarRefusal::LoweringWorkExhausted { .. }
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
    }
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

    use ix_trace_rs::trace;
    use serde_json::json;

    use super::*;

    #[trace("FR-015-AC-22", "FR-015-AC-25", "FR-015-AC-44", "FR-015-AC-45")]
    #[test]
    fn lowerer_dependency_census_validates_normalizes_and_sets_readiness() {
        let required = ProofDependencyRequest {
            proof_id: "proof_a",
            kind: ProofDependencyKind::Required,
            state: ProofDependencyState::Passed,
            original_path: None,
            replacement_path: None,
        };
        let invalid = [
            (
                vec![ProofDependencyRequest { proof_id: "", ..required }],
                InvalidObligationItem::EmptyProofDependencyIdentity { index: 0 },
            ),
            (
                vec![required, required],
                InvalidObligationItem::DuplicateProofDependencyIdentity {
                    index: 1,
                    first_index: 0,
                },
            ),
            (
                vec![ProofDependencyRequest {
                    state: ProofDependencyState::Assumed,
                    ..required
                }],
                InvalidObligationItem::InconsistentProofDependency { index: 0 },
            ),
            (
                vec![ProofDependencyRequest {
                    original_path: Some("crate::predicate"),
                    ..required
                }],
                InvalidObligationItem::InconsistentProofDependency { index: 0 },
            ),
            (
                vec![ProofDependencyRequest {
                    kind: ProofDependencyKind::Assumed,
                    state: ProofDependencyState::Assumed,
                    original_path: Some("crate::predicate"),
                    ..required
                }],
                InvalidObligationItem::NonRequiredProofDependency { index: 0 },
            ),
        ];
        for (dependencies, expected) in invalid {
            assert_eq!(validate_v2_dependencies(&dependencies), Err(expected));
        }

        let dependency = |proof_id, state| ProofDependencyRequest {
            proof_id,
            kind: ProofDependencyKind::Required,
            state,
            original_path: None,
            replacement_path: None,
        };
        let passed = [
            dependency("proof_b", ProofDependencyState::Passed),
            dependency("proof_a", ProofDependencyState::Passed),
        ];
        let reordered = [passed[1], passed[0]];
        let ready = validate_v2_dependencies(&passed).unwrap();
        assert_eq!(ready, validate_v2_dependencies(&reordered).unwrap());
        assert_eq!(
            crate::kani::census::dependency_readiness(&ready),
            ProofReadiness::Ready
        );
        assert_eq!(ready[0].proof_id, "proof_a");
        assert_eq!(ready[1].proof_id, "proof_b");
        for state in [ProofDependencyState::Missing, ProofDependencyState::Failed] {
            let incomplete = validate_v2_dependencies(&[
                dependency("proof_a", state),
                dependency("proof_b", ProofDependencyState::Passed),
            ])
            .unwrap();
            assert_eq!(
                crate::kani::census::dependency_readiness(&incomplete),
                ProofReadiness::Incomplete
            );
        }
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
    type Bank::Account to "Ledger" { balance to "cents"; };
    population Bank::accounts to "accounts";
    operation Bank::Account::withdraw to "Ledger::debit" receiver "self" (amount to "debit");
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
        assert!(
            harness
                .rust
                .contents
                .contains("::filament_user_crate::Ledger { cents:")
        );
        assert!(harness.rust.contents.contains(" as i16"));
        assert!(
            harness.rust.contents.contains(
                "::filament_user_crate::Ledger::debit(&mut linked_state, parameter_amount_current as i8)"
            ),
            "{}",
            harness.rust.contents
        );
        assert!(
            harness
                .rust
                .contents
                .contains("i128::from(linked_state.cents)")
        );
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
    type Bank::Account to "Ledger" { balance to "cents"; audit to "audit"; };
    population Bank::accounts to "accounts";
    operation Bank::Account::deposit to "Ledger::result" receiver "self" ();
}
"#;
        let generate = |twin: linked_twin::Twin| {
            let link = bound_link::link_for(&twin, "DepositResult", relation, user.path());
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
        let outcome = generate(linked_twin::Twin::with_bounded_result_postcondition());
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
        let outcome = generate(
            linked_twin::Twin::with_bounded_result_postcondition_condition(
                "result >= 0 and self.balance >= 0",
            ),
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

    #[test]
    fn linked_result_postcondition_records_typed_assumptions() {
        let twin = linked_twin::Twin::with_bounded_result_postcondition_condition(
            "result >= 0 and self.balance >= 0",
        );
        let user = tempfile::tempdir().unwrap();
        std::fs::create_dir(user.path().join("src")).unwrap();
        std::fs::write(
            user.path().join("Cargo.toml"),
            "[package]\nname = \"linked-bank-assumptions\"\nversion = \"0.0.0\"\n",
        )
        .unwrap();
        std::fs::write(
            user.path().join("src/lib.rs"),
            "pub struct Ledger { pub cents: i16, pub audit: i16 }\nimpl Ledger { pub fn result(&mut self) -> i16 { 0 } }",
        )
        .unwrap();
        let relation = r#"
profile link = "filament.model.complete/v1";
abstraction Bindings using link {
    type Bank::Account to "Ledger" { balance to "cents"; audit to "audit"; };
    population Bank::accounts to "accounts";
    operation Bank::Account::deposit to "Ledger::result" receiver "self" ();
}
"#;
        let link = bound_link::link_for(&twin, "DepositResult", relation, user.path());
        let (package, clause) = twin.emitted_package("DepositResult");
        let claim = claim_for(&package, &clause);
        let item = ObligationItem::V2Clause {
            package: &package,
            clause: &clause,
            claim: &claim,
            link: Some(link.as_link()),
            dependencies: None,
        };
        let outcome = negotiate_kani_native_obligations(
            crate::generation_context::generation_context!(),
            &KaniObligationRequest {
                ceilings: crate::kani::test_support::proof_ceilings::proof_ceilings(),
                items: std::slice::from_ref(&item),
                unwind: crate::kani::abi::KaniUnwind::Explicit(4),
            },
        )
        .unwrap();
        let KaniObligationOutcome::Emitted {
            v2_clause_harnesses,
            ..
        } = outcome
        else {
            panic!("linked postcondition is emitted: {:?}", outcome.records());
        };
        let [harness] = v2_clause_harnesses.as_slice() else {
            panic!("one linked postcondition harness is emitted");
        };
        let crate::kani::identity::KaniAssumptionList::Entries(entries) = harness.assumption_list()
        else {
            panic!("linked postcondition exposes complete typed input domains");
        };
        assert!(!entries.is_empty());
        assert!(harness.has_valid_provenance());
    }

    /// A claim that matches `clause`: its true occurrence and kind, with the selected clause's own
    /// parameters and state reads read back from the generator's refusal when it names them.
    fn claim_for(
        package: &filament_contract_model::CheckedPackageV2,
        clause: &filament_contract_model::CheckedNodeId,
    ) -> V2ClauseObligationClaim {
        use crate::kani::identity::V2ClauseObligationRecord;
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
            obligation: crate::kani::test_support::clause_obligation(package, clause),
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
        let mut budget = filament_contract_model::NativeJoinBudget::new(16_000_000, 1_000_000);
        let cancel = filament_exact::Cancel::new();
        let context = &mut GenerationContext::new(&mut budget, &cancel);
        request_lookup_work::take();
        request_lookup_work::take_clause_views();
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
        assert_eq!(
            request_lookup_work::take(),
            left.source_map().len() + right.source_map().len()
        );
        assert_eq!(request_lookup_work::take_clause_views(), 2);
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
        let oracle = crate::oracle::clause::generate_v2_clause_oracle(&package, &clause).unwrap();
        assert_eq!(expected.len(), 1);
        assert!(expected[0].rust.contents.contains(&oracle.source));
        for items in [[good, refused], [refused, good]] {
            let actual = evaluate(&items);
            for (index, item) in items.iter().enumerate() {
                let mut record = evaluate(&[*item]).records()[0].clone();
                record.request_index = index;
                assert_eq!(
                    actual.records()[index],
                    record,
                    "exact record and source occurrence order"
                );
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

    // IR-276 AC-5 work measurement, not an unrelated FR behavior trace claim.
    #[test]
    fn request_v2_clause_lookups_share_graph_and_source_work() {
        let mut excessive_work = Vec::new();
        for clause_count in [8, 16, 32] {
            let names = (0..clause_count)
                .map(|i| format!("Clause{i}"))
                .collect::<Vec<_>>();
            let declarations = names
                .iter()
                .map(|name| (name.as_str(), "deposit", "balance"))
                .collect::<Vec<_>>();
            let twin = native_twin::Twin::build(&model::GRANTED, &declarations, 0);
            let mut source = String::from_utf8(twin.unit.clone()).unwrap();
            for (index, name) in names.iter().enumerate() {
                let original = format!(
                    "post {name} using v on Bank::Account::deposit {{ self.balance >= pre(self.balance) }}"
                );
                let distinct = format!(
                    "post {name} using v on Bank::Account::deposit {{ self.balance >= {index} }}"
                );
                assert!(source.contains(&original));
                source = source.replace(&original, &distinct);
            }
            let located = call_site::<fsl_package::UseEmissionBudget, _>(
                &fsl_cst::ParserContext::new(),
                fsl_foundation::SourceIdentity::new("agent-ix", "test:state-frame-twin"),
                fsl_replay_spine::spine::call_site::CallSiteUnit::new(
                    "state-frame-twin".to_owned(),
                    "test:state-frame-twin",
                    source.as_bytes(),
                ),
                &fsl_model_intake::package_input([twin.domain.as_slice()])
                    .expect("twin domain package is valid"),
                &fsl_replay_spine::spine::DependencyInput::default(),
                &filament_codegen_replay::replay::function::ReplayClocks::default()
                    .request(("agent-ix".to_owned(), "test:state-frame-twin".to_owned()))
                    .expect("empty clock rows are well formed"),
                &fsl_replay_base::outcome::call_site_refusal::ClauseName(
                    filament_exact::Identifier::new(&names[0]).unwrap(),
                ),
            )
            .expect("distinct authored FSL clauses compile through the owner");
            let mut evidence = filament_contract_model::CheckedPackageEvidence::new();
            evidence
                .insert_domain_package_document("test/bank", twin.domain.clone())
                .unwrap();
            evidence.support_feature("filament.value.complete/v1");
            let package = match CheckedPackageV2::read(
                &located.package,
                filament_contract_model::CheckedPackageReadLimits::bounded(),
                &evidence,
            ) {
                filament_contract_model::CheckedPackageV2ReadResult::Admitted(package) => *package,
                other => panic!("owner source is admitted: {other:?}"),
            };
            let clauses = package
                .resolved_graph()
                .nodes
                .iter()
                .filter(|node| &*node.node_tag == "state" && &*node.semantic_form == "state_clause")
                .map(|node| &node.node_id)
                .collect::<Vec<_>>();
            assert_eq!(
                clauses.len(),
                clause_count,
                "actual admitted authored population"
            );
            for count in [2, 4, 8] {
                let claims = clauses
                    .iter()
                    .take(count)
                    .map(|clause| claim_for(&package, clause))
                    .collect::<Vec<_>>();
                let items = clauses
                    .iter()
                    .take(count)
                    .zip(&claims)
                    .map(|(clause, claim)| ObligationItem::V2Clause {
                        package: &package,
                        clause,
                        claim,
                        link: None,
                        dependencies: None,
                    })
                    .collect::<Vec<_>>();
                let request = KaniObligationRequest {
                    ceilings: crate::kani::test_support::proof_ceilings::proof_ceilings(),
                    items: &items,
                    unwind: crate::kani::abi::KaniUnwind::Explicit(8),
                };
                request_lookup_work::take();
                request_lookup_work::take_clause_views();
                let outcome = negotiate_kani_obligations(
                    crate::generation_context::generation_context!(),
                    &request,
                )
                .expect("well-formed admitted request");
                let source_visits = request_lookup_work::take();
                let clause_views = request_lookup_work::take_clause_views();
                let graph_size = package.resolved_graph().nodes.len();
                let source_size = package.source_map().len();
                assert!(source_size > 0);
                println!(
                    "IR276_WORK K={count} R={graph_size} S={source_size} source_visits={source_visits} clause_view_builds={clause_views}"
                );
                assert_eq!(outcome.records().len(), count);
                for (index, item) in items.iter().enumerate() {
                    let single_items = [*item];
                    let single = negotiate_kani_obligations(
                        crate::generation_context::generation_context!(),
                        &KaniObligationRequest {
                            items: &single_items,
                            ..request
                        },
                    )
                    .expect("independent single-item baseline");
                    let mut expected = single.records()[0].clone();
                    expected.request_index = index;
                    assert_eq!(
                        outcome.records()[index],
                        expected,
                        "typed refusal, source order and role unchanged"
                    );
                }
                let repeated = negotiate_kani_obligations(
                    crate::generation_context::generation_context!(),
                    &request,
                )
                .unwrap();
                assert_eq!(outcome, repeated, "complete deterministic output");
                if source_visits != source_size || clause_views != 1 {
                    excessive_work.push((
                        count,
                        graph_size,
                        source_size,
                        source_visits,
                        clause_views,
                    ));
                }
            }
        }
        assert!(
            excessive_work.is_empty(),
            "request-level graph/source scans repeat per item: {excessive_work:?}"
        );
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
        let selection =
            QualifiedName::new(vec![filament_exact::Identifier::new("inspect").unwrap()]).unwrap();
        let package_name = format!("ir276-collection-request-{quantifiers}");
        let located = call_site::<fsl_package::UseEmissionBudget, _>(
            &fsl_cst::ParserContext::new(),
            fsl_foundation::SourceIdentity::new("agent-ix", package_name.as_str()),
            fsl_replay_spine::spine::call_site::CallSiteUnit::new(
                package_name.clone(),
                package_name.as_str(),
                source.as_bytes(),
            ),
            &fsl_model_intake::package_input([domain.as_slice()])
                .expect("the authored domain package is valid"),
            &fsl_replay_spine::spine::DependencyInput::default(),
            &filament_codegen_replay::replay::function::ReplayClocks::default()
                .request(("agent-ix".to_owned(), package_name.clone()))
                .expect("empty clock rows are well formed"),
            &selection,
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
                fsl_package::wire_id::structural_key(&node.node_id)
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
        use filament_contract_model::{CheckedTraversalBudgetError, NativeJoinBudget};
        use filament_exact::Cancel;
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
        let mut prefix_budget = NativeJoinBudget::new(16_000_000, 1_000_000);
        let mut prefix = GenerationContext::new(&mut prefix_budget, &cancel);
        prefix.charge(0, "classify Kani obligation").unwrap();
        assert!(checked_rule_source(rule, &mut prefix, 0).unwrap().is_some());
        CheckedLookup::new(&package, &mut prefix, 0).unwrap();
        prefix.charge(0, "lower checked Kani collection").unwrap();
        let funded_work = prefix_budget.consumed().work + 1;
        let mut budget = NativeJoinBudget::new(funded_work, 1_000_000);
        let request = KaniObligationRequest {
            ceilings: crate::kani::test_support::proof_ceilings::proof_ceilings(),
            items: &items,
            unwind: crate::kani::abi::KaniUnwind::Explicit(8),
        };
        let result =
            negotiate_kani_obligations(&mut GenerationContext::new(&mut budget, &cancel), &request);
        assert!(
            matches!(
                result,
                Err(KaniObligationError::Stopped(CheckedTraversalBudgetError::Exhausted { locus, paid, .. }))
                if locus == GenerationContext::locus(0, "index Kani collection node")
                    && paid.work == funded_work
            ),
            "{result:?}"
        );

        let mut complete_budget = NativeJoinBudget::new(16_000_000, 1_000_000);
        let complete = negotiate_kani_obligations(
            &mut GenerationContext::new(&mut complete_budget, &cancel),
            &request,
        )
        .unwrap();
        assert!(complete.checked_rule_harness(0).is_some());
        let funded_work = complete_budget.consumed().work - 1;
        let mut budget = NativeJoinBudget::new(funded_work, 1_000_000);
        let result =
            negotiate_kani_obligations(&mut GenerationContext::new(&mut budget, &cancel), &request);
        assert!(
            matches!(
                result,
                Err(KaniObligationError::Stopped(CheckedTraversalBudgetError::Exhausted { locus, paid, .. }))
                if locus == GenerationContext::locus(0, "render Kani collection")
                    && paid.work == funded_work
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
                        let mut record = baseline.records()[0].clone();
                        record.request_index = index;
                        assert_eq!(actual.records()[index], record, "complete ordered record");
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
            let mut record = baseline.records()[0].clone();
            record.request_index = index;
            assert_eq!(actual.records()[index], record);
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
