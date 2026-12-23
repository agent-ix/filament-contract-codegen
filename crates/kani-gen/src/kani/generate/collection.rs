//! Source-bound collection domains derived from admitted V2 model-field projections.
//!
//! This module deliberately does not infer a field from its display name or select a model
//! declaration by type. The projection's admitted declaration identity and member name select
//! the retained field table; unsupported shapes remain typed refusals for the negotiator.

mod link;
mod native;
mod operation;

pub(super) use link::CollectionLinkError;

pub use native::render_native_collection_agreement_operations;

use filament_contract_model::{
    ApplicationOperator, CheckedCollectionKind, CheckedMemberType, CheckedNodeId, CheckedNodeTag,
    CheckedPackageV2, CheckedSemanticNodeV2, CheckedTerm, ContractSourceV1, LiteralKind,
    StateClauseKind,
};
use std::{borrow::Borrow, collections::BTreeMap};

use crate::{
    core::artifact::MAX_GENERATED_SOURCE_BYTES,
    kani::{
        abi::{adapter_options, readable_component, witness_options, KaniSolver},
        generate::{
            outcome::{CollectionUnsupportedReason, KaniObligationRequest, UnsupportedObligation},
            record::{harness_path, record},
            render,
            spec::{
                CollectionElement, CollectionQuantifier, CollectionSpec, HarnessSpec,
                HarnessSpecError,
            },
        },
        identity::{
            CollectionElementIdentity, CollectionIfBranch, CollectionKindIdentity,
            CollectionObligationIdentity, CollectionPreconditionIdentity,
            CollectionPredicateIdentity, KaniCollectionObligationHarness,
            KaniV2ClauseObligationHarness, ObligationKind, ProofDependencySnapshot,
            ScalarIntegerRepresentation, SymbolicBounds, V2ClauseElementDomain,
            V2ClauseObligationIdentity, V2ClauseParameter, V2ClauseRead, V2ClauseSelection,
        },
    },
};

/// A primitive element domain the current symbolic collection renderer can represent exactly.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CollectionElementDomain {
    /// Both Boolean values.
    Boolean,
    /// An inclusive bounded integer interval.
    Integer { minimum: i128, maximum: i128 },
}

/// The admitted selected model field and its inclusive collection bounds.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CollectionFieldDomain {
    /// Selected function or state clause whose body contains the quantifier.
    pub function: CheckedNodeId,
    /// Quantifier node selected by the request.
    pub quantifier: CheckedNodeId,
    /// Model object declaration containing the selected field.
    pub declaration: CheckedNodeId,
    /// Exact admitted field name.
    pub field_name: String,
    /// Collection query/projection node in the checked graph.
    pub projection: CheckedNodeId,
    /// Inclusive collection cardinality bounds.
    pub minimum_length: u64,
    /// Inclusive collection cardinality bounds.
    pub maximum_length: u64,
    /// Authored ordering and uniqueness rule.
    pub kind: CollectionKindIdentity,
    /// Domain of every element.
    pub element: CollectionElementDomain,
    /// Exact element type node reached through the admitted collection type.
    pub element_type: CheckedNodeId,
    /// Exact FSL quantifier operation.
    pub quantifier_operation: String,
    /// Exact predicate node.
    pub predicate: CollectionPredicateIdentity,
    /// Predicate node identity.
    pub predicate_id: CheckedNodeId,
}

/// Why a checked collection projection cannot be assigned a symbolic slot layout.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum CollectionDomainRefusal {
    /// The graph node, operation, operand, or checked type did not have the required shape.
    UnsupportedShape,
    /// The admitted selected model field has no finite collection maximum.
    RequiresBound { unbounded_type: CheckedNodeId },
    /// The exact declaration/member pair does not resolve in the retained model field table.
    FieldNotAdmitted,
    /// The retained field form has no supported symbolic layout.
    UnsupportedFieldType,
    /// The checked range has no inhabitants.
    UnsatisfiableElementDomain,
    /// The whole operation context has no exact supported construction or evaluation.
    OperationContext(CollectionUnsupportedReason),
}

/// Collection lowering keeps an admitted refusal separate from owner-issued termination.
#[derive(Debug)]
pub(super) enum CollectionOperationLoweringError {
    Refused(CollectionDomainRefusal),
    Stopped(filament_contract_model::Stop),
}

impl From<CollectionDomainRefusal> for CollectionOperationLoweringError {
    fn from(refusal: CollectionDomainRefusal) -> Self {
        Self::Refused(refusal)
    }
}

impl From<filament_contract_model::Stop> for CollectionOperationLoweringError {
    fn from(stop: filament_contract_model::Stop) -> Self {
        Self::Stopped(stop)
    }
}

/// A completely checked collection claim ready for deterministic rendering.
pub(super) struct LoweredCollectionClaim {
    pub(super) dependencies: ProofDependencySnapshot,
    pub(super) package: ContractSourceV1,
    pub(super) field: Option<CollectionFieldDomain>,
    operation: Option<operation::LoweredOperation>,
}

/// First admitted graph entries, retained in source order for collection lowering.
pub(super) struct CollectionGraph<'a> {
    package: &'a CheckedPackageV2,
    index: CollectionNodeIndex<'a>,
    preconditions: BTreeMap<&'a CheckedNodeId, Vec<&'a CheckedSemanticNodeV2>>,
}

struct CollectionNodeIndex<'a> {
    package: Option<&'a CheckedPackageV2>,
    by_id: FirstMatchIndex<&'a CheckedNodeId, &'a CheckedSemanticNodeV2>,
}

#[cfg(test)]
thread_local! {
    static COLLECTION_GRAPH_BUILD_COUNT: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    static COLLECTION_NODE_INDEX_BUILD_COUNT: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// Read and reset the number of real admitted collection graph constructions on this test thread.
#[cfg(test)]
pub fn take_collection_graph_builds() -> usize {
    COLLECTION_GRAPH_BUILD_COUNT.with(|count| count.replace(0))
}

struct FirstMatchIndex<K, V> {
    entries: BTreeMap<K, V>,
}

impl<K: Ord, V> FirstMatchIndex<K, V> {
    fn new() -> Self {
        Self {
            entries: BTreeMap::new(),
        }
    }

    fn insert_first(&mut self, key: K, value: V) {
        self.entries.entry(key).or_insert(value);
    }

    fn get<Q: Ord + ?Sized>(&self, key: &Q) -> Option<&V>
    where
        K: Borrow<Q>,
    {
        self.entries.get(key)
    }
}

impl<'a> CollectionGraph<'a> {
    pub(super) fn try_new<E>(
        package: &'a CheckedPackageV2,
        mut admit_node: impl FnMut(&'static str) -> Result<(), E>,
    ) -> Result<Self, E> {
        #[cfg(test)]
        COLLECTION_GRAPH_BUILD_COUNT.with(|count| count.set(count.get() + 1));
        let mut index =
            CollectionNodeIndex::try_from_nodes(package.resolved_graph().nodes.iter(), || {
                admit_node("index Kani collection node")
            })?;
        index.package = Some(package);
        Ok(Self {
            package,
            index,
            preconditions: try_preconditions_by_anchor(package, || {
                admit_node("index Kani collection precondition")
            })?,
        })
    }

    #[cfg(test)]
    pub(super) fn new(package: &'a CheckedPackageV2) -> Self {
        match Self::try_new(package, |_| Ok::<(), std::convert::Infallible>(())) {
            Ok(graph) => graph,
            Err(never) => match never {},
        }
    }
}

/// The admitted sibling set shared by collection lowering and request validation.
pub(super) fn preconditions_by_anchor(
    package: &CheckedPackageV2,
) -> BTreeMap<&CheckedNodeId, Vec<&CheckedSemanticNodeV2>> {
    match try_preconditions_by_anchor(package, || Ok::<(), std::convert::Infallible>(())) {
        Ok(preconditions) => preconditions,
        Err(never) => match never {},
    }
}

fn try_preconditions_by_anchor<E>(
    package: &CheckedPackageV2,
    mut admit_node: impl FnMut() -> Result<(), E>,
) -> Result<BTreeMap<&CheckedNodeId, Vec<&CheckedSemanticNodeV2>>, E> {
    let mut preconditions = BTreeMap::<_, Vec<_>>::new();
    for node in &package.resolved_graph().nodes {
        admit_node()?;
        let Some(CheckedTerm::Application {
            operation,
            arguments,
            ..
        }) = package.term(&node.node_id)
        else {
            continue;
        };
        if operation.state_clause_kind().ok().flatten() == Some(StateClauseKind::Precondition) {
            if let Some(CheckedTerm::Reference { target }) = arguments.get(1) {
                preconditions.entry(target).or_default().push(node);
            }
        }
    }
    Ok(preconditions)
}

impl<'a> CollectionNodeIndex<'a> {
    fn try_from_nodes<E>(
        nodes: impl IntoIterator<Item = &'a CheckedSemanticNodeV2>,
        mut admit_node: impl FnMut() -> Result<(), E>,
    ) -> Result<Self, E> {
        #[cfg(test)]
        COLLECTION_NODE_INDEX_BUILD_COUNT.with(|count| count.set(count.get() + 1));
        let mut by_id = FirstMatchIndex::new();
        for node in nodes {
            admit_node()?;
            by_id.insert_first(&node.node_id, node);
        }
        Ok(Self {
            package: None,
            by_id,
        })
    }

    #[cfg(test)]
    fn from_nodes(nodes: impl IntoIterator<Item = &'a CheckedSemanticNodeV2>) -> Self {
        match Self::try_from_nodes(nodes, || Ok::<(), std::convert::Infallible>(())) {
            Ok(index) => index,
            Err(never) => match never {},
        }
    }

    fn node(&self, id: &CheckedNodeId) -> Option<&'a CheckedSemanticNodeV2> {
        self.by_id.get(id).copied()
    }

    fn term(&self, node: &CheckedSemanticNodeV2) -> Option<&'a CheckedTerm> {
        self.package?.term(&node.node_id)
    }
}

/// Canonical digest of the complete semantic identity used to shorten generated Rust symbols.
/// The short symbol is only a path component; the persisted proof record retains the full fields.
fn collection_symbol_digest<T: serde::Serialize + ?Sized>(
    identity_preimage: &T,
) -> Result<String, UnsupportedObligation> {
    let value = crate::core::canonical::preimage_value(identity_preimage)
        .map_err(|_| UnsupportedObligation::RenderFailed)?;
    let digest = crate::core::canonical::content_digest(&value)
        .map_err(|_| UnsupportedObligation::RenderFailed)?;
    Ok(digest.iter().map(|byte| format!("{byte:02x}")).collect())
}

fn collection_harness_symbols(digest: &str) -> (String, String) {
    const SYMBOL_DIGEST_HEX_LEN: usize = 24;
    let symbol_digest = &digest[..SYMBOL_DIGEST_HEX_LEN];
    (
        format!("kob_collection_{symbol_digest}"),
        format!("prove_collection_{symbol_digest}"),
    )
}

/// Whether two generated collection harnesses would occupy the same Rust/Kani path while
/// representing different complete semantic identities.
pub(super) fn collection_symbols_conflict<I: PartialEq>(
    existing_module: &str,
    existing_harness: &str,
    existing_identity: &I,
    candidate_module: &str,
    candidate_harness: &str,
    candidate_identity: &I,
) -> bool {
    existing_module == candidate_module
        && existing_harness == candidate_harness
        && existing_identity != candidate_identity
}

/// Resolve one selected claim before rendering; no caller-provided field or domain is accepted.
pub(super) fn lower_collection_claim(
    graph: &CollectionGraph<'_>,
    function_id: &CheckedNodeId,
    quantifier_id: &CheckedNodeId,
    bounds: &filament_exact::Bounds,
    _storage: &filament_exact::StorageBudget,
) -> Result<LoweredCollectionClaim, CollectionOperationLoweringError> {
    bounds.poll()?;
    let quantifier = graph
        .index
        .node(quantifier_id)
        .ok_or(CollectionDomainRefusal::UnsupportedShape)?;
    let field = resolve_collection_field(
        graph.package,
        &graph.index,
        function_id,
        quantifier,
        CollectionClaimRole::Direct,
    )?;
    Ok(LoweredCollectionClaim {
        dependencies: ProofDependencySnapshot::default(),
        package: ContractSourceV1 {
            name: graph.package.name().into(),
            lock: graph.package.lock().clone(),
        },
        field: Some(field),
        operation: None,
    })
}

/// Resolve a complete collection operation clause and its whole admitted object state.
/// A selected quantifier identifies its field; the oracle retains every supported conjunct.
pub(super) fn lower_collection_operation(
    graph: &CollectionGraph<'_>,
    clause_id: &CheckedNodeId,
    obligation: &crate::kani::identity::V2ClauseObligationClaim,
    bounds: &filament_exact::Bounds,
    storage: &filament_exact::StorageBudget,
) -> Result<LoweredCollectionClaim, CollectionOperationLoweringError> {
    bounds.poll()?;
    if crate::core::ir::frame::is_imported_operation_clause(graph.package, clause_id) {
        return Err(CollectionDomainRefusal::UnsupportedShape.into());
    }
    let claim = graph
        .index
        .node(clause_id)
        .ok_or(CollectionDomainRefusal::UnsupportedShape)?;
    let (kind, _, body) =
        state_clause_parts(&graph.index, claim).ok_or(CollectionDomainRefusal::UnsupportedShape)?;
    let role = match kind {
        StateClauseKind::Precondition => CollectionClaimRole::Precondition,
        StateClauseKind::Postcondition => CollectionClaimRole::Postcondition,
        _ => return Err(CollectionDomainRefusal::UnsupportedShape.into()),
    };
    let field = if operation::has_collection_expression(graph, &body, bounds)? {
        None
    } else {
        let quantifier = operation::first_quantifier(graph, &body)
            .ok_or(CollectionDomainRefusal::UnsupportedShape)?;
        Some(resolve_collection_field(
            graph.package,
            &graph.index,
            clause_id,
            quantifier,
            role,
        )?)
    };
    let operation = operation::lower(
        graph,
        clause_id,
        field.as_ref(),
        obligation,
        bounds,
        storage,
    )?;
    Ok(LoweredCollectionClaim {
        dependencies: ProofDependencySnapshot::default(),
        package: ContractSourceV1 {
            name: graph.package.name().into(),
            lock: graph.package.lock().clone(),
        },
        field,
        operation: Some(operation),
    })
}

impl LoweredCollectionClaim {
    pub(super) fn set_dependencies(&mut self, dependencies: ProofDependencySnapshot) {
        self.dependencies = dependencies;
    }
}

struct CollectionNodeLabels {
    function: String,
    quantifier: String,
    projection: String,
    declaration: String,
    element_type: String,
    predicate: String,
    operation_clause: Option<String>,
}

#[derive(Debug)]
enum CollectionNodeLabelError {
    Stopped(filament_exact::Stop),
    Refused,
}

fn node_labels(
    lowered: &LoweredCollectionClaim,
    bounds: &filament_exact::Bounds,
    storage: &filament_exact::StorageBudget,
) -> Result<CollectionNodeLabels, CollectionNodeLabelError> {
    let field = lowered.field.as_ref();
    let fallback = field
        .map(|field| &field.function)
        .or_else(|| {
            lowered
                .operation
                .as_ref()
                .map(|operation| &operation.clause)
        })
        .ok_or(CollectionNodeLabelError::Refused)?;
    let label = |node: &CheckedNodeId| {
        super::outcome::node_label(node, bounds, storage).map_err(CollectionNodeLabelError::Stopped)
    };
    Ok(CollectionNodeLabels {
        function: label(field.map_or(fallback, |field| &field.function))?,
        quantifier: label(field.map_or(fallback, |field| &field.quantifier))?,
        projection: label(field.map_or(fallback, |field| &field.projection))?,
        declaration: label(field.map_or(fallback, |field| &field.declaration))?,
        element_type: label(field.map_or(fallback, |field| &field.element_type))?,
        predicate: label(field.map_or(fallback, |field| &field.predicate_id))?,
        operation_clause: lowered
            .operation
            .as_ref()
            .map(|operation| label(&operation.clause))
            .transpose()?,
    })
}

pub(super) fn render_collection_with_context(
    context: &mut super::context::GenerationContext,
    index: usize,
    request: &KaniObligationRequest<'_>,
    lowered: &LoweredCollectionClaim,
) -> Result<
    Result<KaniCollectionObligationHarness, UnsupportedObligation>,
    super::outcome::KaniObligationError,
> {
    let labels = match node_labels(lowered, context.bounds(), context.storage()) {
        Ok(labels) => labels,
        Err(CollectionNodeLabelError::Stopped(stop)) => {
            return Err(super::outcome::KaniObligationError::Stopped(stop));
        }
        Err(CollectionNodeLabelError::Refused) => {
            return Ok(Err(UnsupportedObligation::RenderFailed));
        }
    };
    context.render(index, "render Kani collection", || {
        render_collection(request, lowered, &labels)
    })
}

pub(super) fn render_collection_operation_with_context(
    context: &mut super::context::GenerationContext,
    index: usize,
    request: &KaniObligationRequest<'_>,
    lowered: &LoweredCollectionClaim,
) -> Result<
    Result<KaniV2ClauseObligationHarness, UnsupportedObligation>,
    super::outcome::KaniObligationError,
> {
    let form = "render Kani collection operation";
    if let Some(operation) = &lowered.operation {
        for _ in &operation.spec.identity.fields {
            context
                .poll_cancellation(index, form)
                .map_err(super::outcome::KaniObligationError::Stopped)?;
        }
        for _ in &operation.spec.identity.parameters {
            context
                .poll_cancellation(index, form)
                .map_err(super::outcome::KaniObligationError::Stopped)?;
        }
    }
    let labels = match node_labels(lowered, context.bounds(), context.storage()) {
        Ok(labels) => labels,
        Err(CollectionNodeLabelError::Stopped(stop)) => {
            return Err(super::outcome::KaniObligationError::Stopped(stop));
        }
        Err(CollectionNodeLabelError::Refused) => {
            return Ok(Err(UnsupportedObligation::RenderFailed));
        }
    };
    context.render(index, form, || {
        render_collection_operation(request, lowered, &labels)
    })
}

/// Render one supported admitted collection claim as a symbolic Kani harness.
fn render_collection(
    request: &KaniObligationRequest<'_>,
    lowered: &LoweredCollectionClaim,
    labels: &CollectionNodeLabels,
) -> Result<KaniCollectionObligationHarness, UnsupportedObligation> {
    let (spec, identity) = prepare_collection(request, lowered, labels)?;
    let rust = render_collection_artifact(&spec, &identity)?;
    let record = record(&spec.path().module.to_string(), &identity, &rust)?;
    let harness = KaniCollectionObligationHarness::generated(identity, rust, record);
    if !harness.has_valid_provenance() {
        return Err(UnsupportedObligation::RenderFailed);
    }
    Ok(harness)
}

/// Validate the admitted symbolic domain and construct the one source-backed layout shared by
/// direct claims and precondition clauses. Neither caller renders an unused second harness.
fn prepare_collection(
    request: &KaniObligationRequest<'_>,
    lowered: &LoweredCollectionClaim,
    labels: &CollectionNodeLabels,
) -> Result<(HarnessSpec, CollectionObligationIdentity), UnsupportedObligation> {
    let field = lowered
        .field
        .as_ref()
        .ok_or(UnsupportedObligation::RenderFailed)?;
    let subject_path = lowered
        .operation
        .as_ref()
        .and_then(|operation| operation.spec.method.as_ref())
        .map_or("", |method| method.function.as_str());
    let minimum_length = collection_i64(i128::from(field.minimum_length), &field.quantifier)?;
    let maximum_length = collection_i64(i128::from(field.maximum_length), &field.quantifier)?;
    let array_len = collection_array_length(field.maximum_length, &field.quantifier)?;
    let required_unwind = field.maximum_length.checked_add(1);
    if required_unwind.is_none()
        || required_unwind.is_some_and(|required| {
            request
                .unwind
                .explicit_bound()
                .is_some_and(|bound| u64::from(bound) < required)
        })
    {
        return Err(UnsupportedObligation::CollectionClaimNotRendered {
            node_id: field.quantifier.clone(),
            reason: crate::kani::generate::outcome::CollectionUnsupportedReason::UnwindBelowCollectionBound {
                required: required_unwind.unwrap_or(u64::MAX),
                supplied: request.unwind.explicit_bound().unwrap_or(0),
            },
        });
    }
    let (element, element_domain) = match field.element {
        CollectionElementDomain::Boolean => (
            CollectionElement::Boolean,
            CollectionElementIdentity::Boolean,
        ),
        CollectionElementDomain::Integer { minimum, maximum } => {
            let minimum = collection_i64(minimum, &field.quantifier)?;
            let maximum = collection_i64(maximum, &field.quantifier)?;
            (
                CollectionElement::Integer { minimum, maximum },
                CollectionElementIdentity::Integer { minimum, maximum },
            )
        }
    };
    let element_storage_bytes = match field.element {
        CollectionElementDomain::Boolean => 1u64,
        CollectionElementDomain::Integer { .. } => 8u64,
    };
    let minimum_required_bytes = field
        .maximum_length
        .checked_mul(element_storage_bytes)
        .and_then(|bytes| bytes.checked_add(8))
        .ok_or_else(|| UnsupportedObligation::CollectionClaimNotRendered {
            node_id: field.quantifier.clone(),
            reason: crate::kani::generate::outcome::CollectionUnsupportedReason::DomainNotRepresentableInHarness,
        })?;
    if minimum_required_bytes > request.ceilings.memory_bytes.get() {
        return Err(UnsupportedObligation::CollectionClaimNotRendered {
            node_id: field.quantifier.clone(),
            reason: crate::kani::generate::outcome::CollectionUnsupportedReason::SymbolicDomainExceedsMemoryCeiling {
                minimum_required_bytes,
                ceiling_bytes: request.ceilings.memory_bytes.get(),
            },
        });
    }
    if field.kind == CollectionKindIdentity::OrderedSet {
        if let Some(capacity) = unique_capacity_exceeded(element, field.maximum_length) {
            return Err(UnsupportedObligation::CollectionClaimNotRendered {
                node_id: field.quantifier.clone(),
                reason: CollectionUnsupportedReason::UniqueElementCapacityExceeded {
                    capacity,
                    declared_maximum: field.maximum_length,
                },
            });
        }
    }
    let quantifier = match field.quantifier_operation.as_str() {
        "filament.op.collection.forall" => CollectionQuantifier::ForAll,
        "filament.op.collection.exists" => CollectionQuantifier::Exists,
        _ => {
            return Err(UnsupportedObligation::CollectionClaimNotRendered {
                node_id: field.quantifier.clone(),
                reason: crate::kani::generate::outcome::CollectionUnsupportedReason::UnsupportedClaimShape,
            });
        }
    };
    let symbol_material = serde_json::to_vec(&(
        lowered
            .operation
            .as_ref()
            .map(|operation| &operation.spec.identity),
        (
            &lowered.package,
            subject_path,
            &labels.function,
            &labels.quantifier,
            &labels.projection,
            &labels.declaration,
            &field.field_name,
            minimum_length,
            maximum_length,
            field.kind,
        ),
        (
            &element_domain,
            &labels.element_type,
            &field.quantifier_operation,
            &labels.predicate,
            &field.predicate,
            KaniSolver::Cadical,
            request.unwind,
            request.ceilings,
        ),
    ))
    .map_err(|_| UnsupportedObligation::RenderFailed)?;
    let digest = collection_symbol_digest(&symbol_material)?;
    // Keep both Rust identifiers short enough for Kani's internal generated filenames. A
    // collision after truncation is detected during request negotiation before artifacts leave
    // this module; the full semantic identity remains in the proof record and artifact identity.
    let (module, harness) = collection_harness_symbols(&digest);
    let path = harness_path(&module, &harness)?;
    let options = adapter_options(
        &path.to_string(),
        request.unwind,
        KaniSolver::Cadical,
        false,
    );
    let witness_options = witness_options(
        &path.to_string(),
        request.unwind,
        KaniSolver::Cadical,
        false,
    );
    let item_name = format!("selected_{}", readable_component(&field.field_name));
    let length_name = format!("{item_name}_len");
    let identity = CollectionObligationIdentity {
        ceilings: request.ceilings,
        package: lowered.package.clone(),
        subject_path: subject_path.to_owned(),
        function_id: field.function.clone(),
        quantifier_id: field.quantifier.clone(),
        projection_id: field.projection.clone(),
        declaration_id: field.declaration.clone(),
        field_name: field.field_name.clone(),
        collection_kind: field.kind,
        minimum_length,
        maximum_length,
        element: element_domain,
        element_type_id: field.element_type.clone(),
        quantifier_operation: field.quantifier_operation.clone(),
        predicate_id: field.predicate_id.clone(),
        predicate: field.predicate.clone(),
        solver: KaniSolver::Cadical,
        unwind: request.unwind,
        options,
        witness_options,
        module_symbol: path.module.clone(),
        harness_symbol: path.harness.clone(),
    };
    let spec = HarnessSpec::new_collection(
        path.clone(),
        CollectionSpec {
            field_name: field.field_name.clone(),
            item_name,
            length_name,
            minimum_length,
            maximum_length,
            array_len,
            kind: field.kind,
            element,
            quantifier,
            predicate: field.predicate.clone(),
        },
        request.unwind,
        KaniSolver::Cadical,
    )
    .map_err(|error| match error {
        HarnessSpecError::InvalidDomain => UnsupportedObligation::CollectionClaimNotRendered {
            node_id: field.quantifier.clone(),
            reason: CollectionUnsupportedReason::DomainNotRepresentableInHarness,
        },
        HarnessSpecError::InvalidUnwind(_)
        | HarnessSpecError::CoverCount(_)
        | HarnessSpecError::LiteralTrueCover
        | HarnessSpecError::CallCount(_)
        | HarnessSpecError::InputAfterCall
        | HarnessSpecError::AssumeAfterCall
        | HarnessSpecError::AssertBeforeCall
        | HarnessSpecError::ForgetBeforeCall
        | HarnessSpecError::ForgetUnbound(_)
        | HarnessSpecError::DuplicateBinding(_) => UnsupportedObligation::RenderFailed,
        HarnessSpecError::InvalidIdentifier(_)
        | HarnessSpecError::InvalidMessage
        | HarnessSpecError::InvalidExpression
        | HarnessSpecError::ForbiddenExpression => UnsupportedObligation::InvalidGeneratedSyntax {
            error: error.to_string(),
        },
    })?;
    Ok((spec, identity))
}

fn render_collection_artifact(
    spec: &HarnessSpec,
    identity: &CollectionObligationIdentity,
) -> Result<crate::core::artifact::Artifact, UnsupportedObligation> {
    let rendered = render::render(spec)?;
    let subjects = [
        crate::core::provenance::node_subject(&identity.function_id),
        crate::core::provenance::node_subject(&identity.quantifier_id),
        crate::core::provenance::node_subject(&identity.projection_id),
        crate::core::provenance::node_subject(&identity.declaration_id),
        crate::core::provenance::node_subject(&identity.element_type_id),
        crate::core::provenance::node_subject(&identity.predicate_id),
    ];
    let source = crate::core::provenance::with_rust_header(
        rendered.contents,
        subjects.iter().map(String::as_str),
    );
    if source.len() > MAX_GENERATED_SOURCE_BYTES {
        return Err(UnsupportedObligation::ResourceLimitExceeded {
            bytes: source.len(),
        });
    }
    if let Err(error) = syn::parse_file(&source) {
        return Err(UnsupportedObligation::InvalidGeneratedSyntax {
            error: error.to_string(),
        });
    }
    Ok(crate::core::artifact::Artifact::new(rendered.path, source))
}

/// Render a source-backed collection clause as its one whole-object operation harness.
/// The shared collection domain is validated before the operation-clause source is rendered.
fn render_collection_operation(
    request: &KaniObligationRequest<'_>,
    lowered: &LoweredCollectionClaim,
    labels: &CollectionNodeLabels,
) -> Result<KaniV2ClauseObligationHarness, UnsupportedObligation> {
    let operation = lowered
        .operation
        .as_ref()
        .ok_or(UnsupportedObligation::RenderFailed)?;
    operation::validate(request, operation, &operation.clause)?;
    if let Some(refusal) = &operation.link_refusal {
        return Err(refusal.refusal());
    }
    let context = &operation.spec.identity;
    let operation_spec = operation.spec.clone();
    let subject_path = operation_spec
        .method
        .as_ref()
        .map_or("", |method| method.function.as_str())
        .to_owned();
    let (spec, rust, collection) = if lowered.field.is_some() {
        let (spec, collection) = prepare_collection(request, lowered, labels)?;
        let spec = spec.into_collection_operation(operation_spec)?;
        let rust = render_collection_artifact(&spec, &collection)?;
        (spec, rust, Some(collection))
    } else {
        let digest = collection_symbol_digest(&(
            &lowered.package,
            labels
                .operation_clause
                .as_deref()
                .ok_or(UnsupportedObligation::RenderFailed)?,
            &subject_path,
            context,
            request.unwind,
            request.ceilings,
        ))?;
        let (module, harness) = collection_harness_symbols(&digest);
        let spec = HarnessSpec::new_collection_operation(
            harness_path(&module, &harness)?,
            operation_spec,
            request.unwind,
            KaniSolver::Cadical,
        )?;
        let mut rust = render::render(&spec)?;
        let subjects = [
            crate::core::provenance::node_subject(&operation.clause),
            crate::core::provenance::node_subject(&context.anchor_id),
        ];
        rust.contents = crate::core::provenance::with_rust_header(
            rust.contents,
            subjects.iter().map(String::as_str),
        );
        (spec, rust, None)
    };
    let assertion = crate::kani::identity::collection_precondition_totality_assertion();
    let lines = rust
        .contents
        .lines()
        .enumerate()
        .filter(|(_, line)| line.trim() == assertion)
        .map(|(index, _)| u32::try_from(index + 1))
        .collect::<Result<Vec<_>, _>>()
        .map_err(|_| UnsupportedObligation::RenderFailed)?;
    let totality_assertion_line = if operation.spec.postcondition {
        None
    } else {
        let [line] = lines.as_slice() else {
            return Err(UnsupportedObligation::RenderFailed);
        };
        Some(*line)
    };
    let identity = V2ClauseObligationIdentity {
        dependencies: lowered.dependencies.dependencies().to_vec(),
        readiness: lowered.dependencies.readiness(),
        proof_execution_state: lowered.dependencies.proof_execution_state(),
        integer_representation: ScalarIntegerRepresentation::General,
        native_integer_selection: None,
        ceilings: request.ceilings,
        package: lowered.package.clone(),
        clause: operation.clause.clone(),
        collection_precondition: totality_assertion_line.map(|totality_assertion_line| {
            CollectionPreconditionIdentity {
                collection,
                totality_assertion_line,
            }
        }),
        collection_operation: Some(context.clone()),
        preservation_operation: None,
        preservation_constraint: None,
        value_clause: None,
        kind: if operation.spec.postcondition {
            ObligationKind::Postcondition
        } else {
            ObligationKind::Precondition
        },
        requires: Vec::new(),
        oracle_symbol: "oracle_clause".to_owned(),
        subject_path,
        arguments: Vec::new(),
        argument_groups: Vec::new(),
        boolean_draws: Vec::new(),
        state_fields: Vec::new(),
        module_symbol: spec.path().module.clone(),
        harness_symbol: spec.path().harness.clone(),
        solver: spec.solver(),
        unwind: spec.unwind(),
        options: spec.options().to_vec(),
        witness_options: spec.witness_options().to_vec(),
    };
    let record = record(&spec.path().module.to_string(), &identity, &rust)?;
    Ok(KaniV2ClauseObligationHarness::generated(
        identity,
        operation.obligation.clone(),
        rust,
        record,
    ))
}

impl LoweredCollectionClaim {
    pub(super) fn retain_link_refusal(
        &mut self,
        refusal: UnsupportedObligation,
    ) -> Result<(), UnsupportedObligation> {
        if let Some(operation) = &mut self.operation {
            operation.link_refusal = Some(operation::CollectionLinkRefusal::from_refusal(refusal)?);
        }
        Ok(())
    }

    /// The whole-object clause's parameters and state reads, as a claim states them. A
    /// sequence-valued field's domain is its inclusive cardinality range plus its element domain
    /// (FR-015-AC-133).
    pub(super) fn operation_selection(&self) -> Option<V2ClauseSelection> {
        let context = &self.operation.as_ref()?.spec.identity;
        Some(operation_selected_reads(context))
    }
}

/// The parameters and state reads a whole-object collection clause draws.
fn operation_selected_reads(
    context: &crate::kani::identity::CollectionOperationIdentity,
) -> V2ClauseSelection {
    let domain = |element: &CollectionElementIdentity| match element {
        CollectionElementIdentity::Boolean => (0, 1),
        CollectionElementIdentity::Integer { minimum, maximum } => (*minimum, *maximum),
    };
    V2ClauseSelection {
        parameters: context
            .parameters
            .iter()
            .map(|parameter| {
                let (minimum, maximum) = domain(&parameter.domain);
                V2ClauseParameter {
                    name: parameter.name.clone(),
                    minimum,
                    maximum,
                }
            })
            .collect(),
        state_reads: context
            .fields
            .iter()
            .map(|field| {
                let (minimum, maximum, element) = match &field.bounds {
                    SymbolicBounds::Boolean => (0, 1, None),
                    SymbolicBounds::Integer { minimum, maximum } => (*minimum, *maximum, None),
                    SymbolicBounds::Sequence {
                        minimum_length,
                        maximum_length,
                        element,
                    } => (*minimum_length, *maximum_length, element_domain(element)),
                };
                V2ClauseRead {
                    declaring_node_id: field.declaring_node_id.clone(),
                    field_name: field.field_name.clone(),
                    minimum,
                    maximum,
                    element,
                }
            })
            .collect(),
    }
}

/// The inclusive element domain of a one-level sequence field. A nested sequence element is
/// refused before any record comparison (`UnsupportedObjectState`), so it has no domain here.
fn element_domain(element: &SymbolicBounds) -> Option<V2ClauseElementDomain> {
    match element {
        SymbolicBounds::Boolean => Some(V2ClauseElementDomain {
            minimum: 0,
            maximum: 1,
        }),
        SymbolicBounds::Integer { minimum, maximum } => Some(V2ClauseElementDomain {
            minimum: *minimum,
            maximum: *maximum,
        }),
        SymbolicBounds::Sequence { .. } => None,
    }
}

fn unique_element_capacity(element: CollectionElement) -> u128 {
    match element {
        CollectionElement::Boolean => 2,
        CollectionElement::Integer { minimum, maximum } => {
            // Renderable i64 endpoints span at most 2^64 values; an inverted range holds none.
            if maximum < minimum {
                0
            } else {
                u128::from(maximum.abs_diff(minimum)) + 1
            }
        }
    }
}

fn unique_capacity_exceeded(element: CollectionElement, declared_maximum: u64) -> Option<u64> {
    let capacity = unique_element_capacity(element);
    // A refused capacity is below the declared maximum, so it fits a u64.
    (u128::from(declared_maximum) > capacity)
        .then(|| u64::try_from(capacity).unwrap_or(declared_maximum))
}

fn collection_i64(value: i128, node_id: &CheckedNodeId) -> Result<i64, UnsupportedObligation> {
    i64::try_from(value).map_err(|_| UnsupportedObligation::CollectionClaimNotRendered {
        node_id: node_id.clone(),
        reason: crate::kani::generate::outcome::CollectionUnsupportedReason::DomainNotRepresentableInI64,
    })
}

fn collection_array_length(
    value: u64,
    node_id: &CheckedNodeId,
) -> Result<usize, UnsupportedObligation> {
    usize::try_from(value).map_err(|_| UnsupportedObligation::CollectionClaimNotRendered {
        node_id: node_id.clone(),
        reason: crate::kani::generate::outcome::CollectionUnsupportedReason::DomainNotRepresentableInHarness,
    })
}

/// The selected field of a declaration's effective fields. A declaration whose fields cannot be
/// listed, and a listing without the selected field, are both `FieldNotAdmitted`: the field is
/// never taken from another declaration. Admitted input reaches neither branch (FSL refuses an
/// ambiguous field set at compile time and the reader validates the declaration), so the lookup is
/// generic over the table to be exercised directly.
fn declared_field<'a, F, E, T: ?Sized>(
    fields: Result<&'a F, E>,
    find: impl FnOnce(&'a F) -> Option<&'a T>,
) -> Result<&'a T, CollectionDomainRefusal> {
    fields
        .ok()
        .and_then(find)
        .ok_or(CollectionDomainRefusal::FieldNotAdmitted)
}

fn admitted_declaration(
    graph: &CollectionNodeIndex<'_>,
    id: &CheckedNodeId,
) -> Result<CheckedNodeId, CollectionDomainRefusal> {
    graph
        .node(id)
        .map(|node| node.node_id.clone())
        .ok_or(CollectionDomainRefusal::FieldNotAdmitted)
}

fn finite_element_domain(
    element: &CheckedMemberType,
    element_type: &CheckedNodeId,
) -> Result<CollectionElementDomain, CollectionDomainRefusal> {
    match element {
        CheckedMemberType::Boolean => Ok(CollectionElementDomain::Boolean),
        CheckedMemberType::IntRange { lower, upper } if lower <= upper => {
            Ok(CollectionElementDomain::Integer {
                minimum: *lower,
                maximum: *upper,
            })
        }
        CheckedMemberType::IntRange { .. } => {
            Err(CollectionDomainRefusal::UnsatisfiableElementDomain)
        }
        CheckedMemberType::Integer
        | CheckedMemberType::String
        | CheckedMemberType::Uuid
        | CheckedMemberType::Timestamp => Err(CollectionDomainRefusal::RequiresBound {
            unbounded_type: element_type.clone(),
        }),
        _ => Err(CollectionDomainRefusal::UnsupportedFieldType),
    }
}

/// Read the admitted state-clause kind, parameters and Boolean body. The direct renderer
/// admits only invariants; a precondition reaches its operation-clause renderer separately.
fn state_clause_parts<'a>(
    graph: &'a CollectionNodeIndex<'_>,
    claim: &'a CheckedSemanticNodeV2,
) -> Option<(StateClauseKind, &'a [CheckedTerm], CheckedNodeId)> {
    if CheckedNodeTag::from_wire(&claim.node_tag) != Some(CheckedNodeTag::State)
        || claim.semantic_form.as_ref() != "state_clause"
    {
        return None;
    }
    let CheckedTerm::Application {
        operator: ApplicationOperator::StateClause,
        operation,
        arguments,
        ..
    } = graph.term(claim)?
    else {
        return None;
    };
    if operation.identity() != Some("filament.op.state.clause") {
        return None;
    }
    let kind = operation.state_clause_kind().ok()??;
    let [parameters, _anchor, body] = arguments.as_slice() else {
        return None;
    };
    Some((kind, aggregate_members(parameters)?, term_target(body)?))
}

#[derive(Clone, Copy, Eq, PartialEq)]
enum CollectionClaimRole {
    Direct,
    Precondition,
    Postcondition,
}

/// The authored parameters of a function or supported state clause, in checked graph order.
fn claim_parameters<'a>(
    graph: &'a CollectionNodeIndex<'_>,
    claim: &'a CheckedSemanticNodeV2,
) -> Option<&'a [CheckedTerm]> {
    match CheckedNodeTag::from_wire(&claim.node_tag)? {
        CheckedNodeTag::Function => graph
            .term(claim)
            .and_then(aggregate_members)
            .and_then(|members| members.first())
            .and_then(|member| match member {
                CheckedTerm::Binding { name, value, .. } if name.as_ref() == "parameters" => {
                    aggregate_members(value)
                }
                _ => None,
            }),
        CheckedNodeTag::State => {
            state_clause_parts(graph, claim).map(|(_, parameters, _)| parameters)
        }
        _ => None,
    }
}

/// The checked Boolean body selected by a function or supported state clause.
fn claim_body(
    graph: &CollectionNodeIndex<'_>,
    claim: &CheckedSemanticNodeV2,
) -> Option<CheckedNodeId> {
    match CheckedNodeTag::from_wire(&claim.node_tag)? {
        CheckedNodeTag::Function => graph
            .term(claim)
            .and_then(aggregate_members)
            .and_then(|members| binding(members, "body"))
            .and_then(term_target),
        CheckedNodeTag::State => state_clause_parts(graph, claim).map(|(_, _, body)| body),
        _ => None,
    }
}

/// Resolve the first (collection) operand of an admitted quantifier to its exact model field.
///
/// Resolution uses the graph's projection declaration identity plus `model_object_fields`; it
/// never picks a declaration by matching a same-typed field elsewhere in the package.
fn resolve_collection_field(
    package: &CheckedPackageV2,
    graph: &CollectionNodeIndex<'_>,
    function_id: &CheckedNodeId,
    quantifier: &CheckedSemanticNodeV2,
    role: CollectionClaimRole,
) -> Result<CollectionFieldDomain, CollectionDomainRefusal> {
    let claim = graph
        .node(function_id)
        .ok_or(CollectionDomainRefusal::UnsupportedShape)?;
    if CheckedNodeTag::from_wire(&claim.node_tag) == Some(CheckedNodeTag::State) {
        let (kind, _, _) =
            state_clause_parts(graph, claim).ok_or(CollectionDomainRefusal::UnsupportedShape)?;
        let expected = match role {
            CollectionClaimRole::Direct => StateClauseKind::Invariant,
            CollectionClaimRole::Precondition => StateClauseKind::Precondition,
            CollectionClaimRole::Postcondition => StateClauseKind::Postcondition,
        };
        if kind != expected {
            return Err(CollectionDomainRefusal::UnsupportedShape);
        }
    } else if role != CollectionClaimRole::Direct {
        return Err(CollectionDomainRefusal::UnsupportedShape);
    }
    let body = claim_body(graph, claim).ok_or(CollectionDomainRefusal::UnsupportedShape)?;
    if !is_top_level_conjunct(graph, &body, &quantifier.node_id) {
        return Err(CollectionDomainRefusal::UnsupportedShape);
    }
    if CheckedNodeTag::from_wire(&quantifier.node_tag) != Some(CheckedNodeTag::Expression)
        || quantifier.semantic_form.as_ref() != "quantify"
    {
        return Err(CollectionDomainRefusal::UnsupportedShape);
    }
    let arguments = graph
        .term(quantifier)
        .and_then(application_arguments)
        .ok_or(CollectionDomainRefusal::UnsupportedShape)?;
    let quantifier_operation = operation_identity(graph, quantifier)
        .filter(|identity| {
            matches!(
                *identity,
                "filament.op.collection.forall" | "filament.op.collection.exists"
            )
        })
        .ok_or(CollectionDomainRefusal::UnsupportedShape)?
        .to_owned();
    let collection_id = term_target(
        arguments
            .first()
            .ok_or(CollectionDomainRefusal::UnsupportedShape)?,
    )
    .ok_or(CollectionDomainRefusal::UnsupportedShape)?;
    let collection = graph
        .node(&collection_id)
        .ok_or(CollectionDomainRefusal::UnsupportedShape)?;
    if CheckedNodeTag::from_wire(&collection.node_tag) != Some(CheckedNodeTag::Expression)
        || collection.semantic_form.as_ref() != "query"
        || operation_identity(graph, collection) != Some("filament.op.record.project")
    {
        return Err(CollectionDomainRefusal::UnsupportedShape);
    }
    let CheckedTerm::Application { operation, .. } = graph
        .term(collection)
        .ok_or(CollectionDomainRefusal::UnsupportedShape)?
    else {
        return Err(CollectionDomainRefusal::UnsupportedShape);
    };
    let (field_declaration, field_name) = operation
        .projection_field()
        .map_err(|_| CollectionDomainRefusal::UnsupportedShape)?
        .ok_or(CollectionDomainRefusal::UnsupportedShape)?;
    let field_name = field_name.to_owned();
    let declaration = admitted_declaration(graph, field_declaration)?;
    verify_claim_receiver(graph, claim, collection, &declaration)?;
    let fields = package.model_object_fields(&declaration);
    let field = declared_field(fields.as_ref(), |fields| fields.field(&field_name))?;
    let Some(CheckedMemberType::Collection {
        kind,
        element,
        bounds,
    }) = field.member_type()
    else {
        return Err(CollectionDomainRefusal::UnsupportedFieldType);
    };
    let kind = match kind {
        CheckedCollectionKind::Sequence => CollectionKindIdentity::Sequence,
        CheckedCollectionKind::OrderedSet => CollectionKindIdentity::OrderedSet,
        CheckedCollectionKind::Set | CheckedCollectionKind::Bag => {
            return Err(CollectionDomainRefusal::UnsupportedFieldType);
        }
    };
    let element_type = collection_element_type(graph, collection, kind)?;
    let element = finite_element_domain(element, &element_type)?;
    let Some((minimum_length, maximum_length)) = bounds else {
        return Err(CollectionDomainRefusal::RequiresBound {
            unbounded_type: collection.semantic_type.clone(),
        });
    };
    if minimum_length > maximum_length {
        return Err(CollectionDomainRefusal::UnsupportedFieldType);
    }
    let Some(CheckedTerm::Binding {
        name: binder_name,
        value: predicate_value,
        ..
    }) = arguments.get(1)
    else {
        return Err(CollectionDomainRefusal::UnsupportedShape);
    };
    let predicate_id =
        term_target(predicate_value).ok_or(CollectionDomainRefusal::UnsupportedShape)?;
    let predicate_node = graph
        .node(&predicate_id)
        .ok_or(CollectionDomainRefusal::UnsupportedShape)?;
    let predicate = resolve_predicate(
        graph,
        claim,
        binder_name,
        predicate_node,
        element,
        &element_type,
    )?;
    Ok(CollectionFieldDomain {
        function: function_id.clone(),
        quantifier: quantifier.node_id.clone(),
        declaration,
        field_name,
        projection: collection.node_id.clone(),
        minimum_length: *minimum_length,
        maximum_length: *maximum_length,
        kind,
        element,
        element_type,
        quantifier_operation,
        predicate,
        predicate_id,
    })
}

/// The operation identity of a `binary` expression predicate. Any other form, a quantity
/// conversion included, is an unsupported shape.
fn binary_predicate_operation<'a>(
    predicate: &CheckedSemanticNodeV2,
    term: Option<&'a CheckedTerm>,
) -> Result<&'a str, CollectionDomainRefusal> {
    if CheckedNodeTag::from_wire(&predicate.node_tag) != Some(CheckedNodeTag::Expression)
        || predicate.semantic_form.as_ref() != "binary"
    {
        return Err(CollectionDomainRefusal::UnsupportedShape);
    }
    let Some(CheckedTerm::Application { operation, .. }) = term else {
        return Err(CollectionDomainRefusal::UnsupportedShape);
    };
    operation
        .identity()
        .ok_or(CollectionDomainRefusal::UnsupportedShape)
}

fn resolve_predicate(
    graph: &CollectionNodeIndex<'_>,
    claim: &CheckedSemanticNodeV2,
    binder_name: &str,
    predicate: &CheckedSemanticNodeV2,
    element: CollectionElementDomain,
    element_type: &CheckedNodeId,
) -> Result<CollectionPredicateIdentity, CollectionDomainRefusal> {
    let operation = binary_predicate_operation(predicate, graph.term(predicate))?;
    let arguments = graph
        .term(predicate)
        .and_then(application_arguments)
        .filter(|arguments| arguments.len() == 2)
        .ok_or(CollectionDomainRefusal::UnsupportedShape)?;
    let parameter_count = claim_parameters(graph, claim)
        .map(<[CheckedTerm]>::len)
        .ok_or(CollectionDomainRefusal::UnsupportedShape)?;
    let is_element = |node: &CheckedSemanticNodeV2| {
        node.semantic_form.as_ref() == "parameter"
            && parameter_name(graph, node) == Some(binder_name)
            && parameter_level(graph, node) == Some(parameter_count as u64)
            && &node.semantic_type == element_type
    };
    if let (CollectionElementDomain::Integer { .. }, "filament.op.integer.le") =
        (element, operation)
    {
        if let Some(selected) = arguments
            .first()
            .and_then(term_target)
            .and_then(|id| graph.node(&id))
            .filter(|node| operation_identity(graph, node) == Some("filament.op.control.if"))
        {
            return resolve_if_at_most(graph, selected, &arguments[1], &is_element, element_type);
        }
    }
    let selected_parameter = arguments
        .iter()
        .filter_map(term_target)
        .filter_map(|id| graph.node(&id))
        .find(|node| is_element(node))
        .ok_or(CollectionDomainRefusal::UnsupportedShape)?;
    // For `>=`, the bound variable must be the left operand. Equality is symmetric.
    let selected_index = arguments
        .iter()
        .position(|argument| term_target(argument).as_ref() == Some(&selected_parameter.node_id))
        .ok_or(CollectionDomainRefusal::UnsupportedShape)?;
    let literal = arguments
        .iter()
        .enumerate()
        .filter(|(index, _)| *index != selected_index)
        .map(|(_, term)| term)
        .next()
        .ok_or(CollectionDomainRefusal::UnsupportedShape)?;
    match (element, operation, selected_index) {
        (CollectionElementDomain::Integer { .. }, "filament.op.integer.ge", 0) => {
            let threshold = integer_literal(graph, literal, element_type)?;
            Ok(CollectionPredicateIdentity::IntegerGreaterOrEqual { threshold })
        }
        (CollectionElementDomain::Integer { .. }, "filament.op.integer.eq", _) => {
            let value = integer_literal(graph, literal, element_type)?;
            Ok(CollectionPredicateIdentity::IntegerEqual { value })
        }
        (CollectionElementDomain::Boolean, "filament.op.boolean.ne", _) => {
            let value = boolean_literal(graph, literal)?;
            Ok(CollectionPredicateIdentity::BooleanNotEqual { value })
        }
        _ => Err(CollectionDomainRefusal::UnsupportedShape),
    }
}

/// `(if element < split then A else B) <= bound`, where each branch is the element or an integer
/// literal. Any other `if` shape stays an unsupported claim shape.
fn resolve_if_at_most(
    graph: &CollectionNodeIndex<'_>,
    conditional: &CheckedSemanticNodeV2,
    bound: &CheckedTerm,
    is_element: &dyn Fn(&CheckedSemanticNodeV2) -> bool,
    element_type: &CheckedNodeId,
) -> Result<CollectionPredicateIdentity, CollectionDomainRefusal> {
    let [condition, then_term, else_term] = graph
        .term(conditional)
        .and_then(application_arguments)
        .ok_or(CollectionDomainRefusal::UnsupportedShape)?
    else {
        return Err(CollectionDomainRefusal::UnsupportedShape);
    };
    let condition_node = term_target(condition)
        .and_then(|id| graph.node(&id))
        .filter(|node| operation_identity(graph, node) == Some("filament.op.integer.lt"))
        .ok_or(CollectionDomainRefusal::UnsupportedShape)?;
    let [left, right] = graph
        .term(condition_node)
        .and_then(application_arguments)
        .ok_or(CollectionDomainRefusal::UnsupportedShape)?
    else {
        return Err(CollectionDomainRefusal::UnsupportedShape);
    };
    if !term_target(left)
        .and_then(|id| graph.node(&id))
        .is_some_and(is_element)
    {
        return Err(CollectionDomainRefusal::UnsupportedShape);
    }
    let split = integer_literal(graph, right, element_type)?;
    let branch = |term: &CheckedTerm| match term_target(term)
        .and_then(|id| graph.node(&id))
        .filter(|node| is_element(node))
    {
        Some(_) => Ok(CollectionIfBranch::Element),
        None => integer_literal(graph, term, element_type)
            .map(|value| CollectionIfBranch::Literal { value }),
    };
    Ok(CollectionPredicateIdentity::IntegerIfAtMost {
        split,
        then_branch: branch(then_term)?,
        else_branch: branch(else_term)?,
        bound: integer_literal(graph, bound, element_type)?,
    })
}

fn collection_element_type(
    graph: &CollectionNodeIndex<'_>,
    collection: &CheckedSemanticNodeV2,
    kind: CollectionKindIdentity,
) -> Result<CheckedNodeId, CollectionDomainRefusal> {
    let expected_form = match kind {
        CollectionKindIdentity::Sequence => "sequence",
        CollectionKindIdentity::OrderedSet => "ordered_set",
        CollectionKindIdentity::Set | CollectionKindIdentity::Bag => {
            return Err(CollectionDomainRefusal::UnsupportedFieldType);
        }
    };
    let type_node = graph
        .node(&collection.semantic_type)
        .ok_or(CollectionDomainRefusal::UnsupportedShape)?;
    let collection_type = match type_node.semantic_form.as_ref() {
        "collection_bounds" => graph
            .node(&type_node.semantic_type)
            .filter(|node| node.semantic_form.as_ref() == expected_form),
        form if form == expected_form => Some(type_node),
        _ => None,
    }
    .ok_or(CollectionDomainRefusal::UnsupportedShape)?;
    let members = graph
        .term(collection_type)
        .and_then(aggregate_members)
        .filter(|members| members.len() == 1)
        .ok_or(CollectionDomainRefusal::UnsupportedShape)?;
    term_target(
        members
            .first()
            .ok_or(CollectionDomainRefusal::UnsupportedShape)?,
    )
    .ok_or(CollectionDomainRefusal::UnsupportedShape)
}

fn verify_claim_receiver(
    graph: &CollectionNodeIndex<'_>,
    claim: &CheckedSemanticNodeV2,
    projection: &CheckedSemanticNodeV2,
    declaration: &CheckedNodeId,
) -> Result<(), CollectionDomainRefusal> {
    let parameters =
        claim_parameters(graph, claim).ok_or(CollectionDomainRefusal::UnsupportedShape)?;
    let parameter_ids = parameters
        .iter()
        .filter_map(term_target)
        .collect::<std::collections::BTreeSet<_>>();
    let receiver = graph
        .term(projection)
        .and_then(application_arguments)
        .and_then(|arguments| arguments.first())
        .and_then(term_target)
        .and_then(|id| graph.node(&id))
        .filter(|node| operation_identity(graph, node) == Some("filament.op.model.deref"))
        .ok_or(CollectionDomainRefusal::UnsupportedShape)?;
    let parameter_id = graph
        .term(receiver)
        .and_then(application_arguments)
        .and_then(|arguments| arguments.first())
        .and_then(term_target)
        .ok_or(CollectionDomainRefusal::UnsupportedShape)?;
    let parameter = graph
        .node(&parameter_id)
        .filter(|node| {
            parameter_ids.contains(&node.node_id) && node.semantic_form.as_ref() == "parameter"
        })
        .ok_or(CollectionDomainRefusal::UnsupportedShape)?;
    let parameter_type = graph
        .node(&parameter.semantic_type)
        .ok_or(CollectionDomainRefusal::UnsupportedShape)?;
    if parameter_type.semantic_form.as_ref() != "reference"
        || !depends_on(graph, &parameter_type.node_id, declaration)
    {
        return Err(CollectionDomainRefusal::UnsupportedShape);
    }
    Ok(())
}

fn parameter_name<'a>(
    graph: &CollectionNodeIndex<'a>,
    node: &CheckedSemanticNodeV2,
) -> Option<&'a str> {
    let members = aggregate_members(graph.term(node)?)?;
    let CheckedTerm::Literal { value, .. } = binding(members, "name")? else {
        return None;
    };
    value.as_str()
}

fn parameter_level(graph: &CollectionNodeIndex<'_>, node: &CheckedSemanticNodeV2) -> Option<u64> {
    let members = aggregate_members(graph.term(node)?)?;
    let CheckedTerm::Literal { value, .. } = binding(members, "level")? else {
        return None;
    };
    value.as_str()?.parse().ok()
}

fn integer_literal(
    graph: &CollectionNodeIndex<'_>,
    term: &CheckedTerm,
    element_type: &CheckedNodeId,
) -> Result<i64, CollectionDomainRefusal> {
    let id = term_target(term).ok_or(CollectionDomainRefusal::UnsupportedShape)?;
    let node = graph
        .node(&id)
        .ok_or(CollectionDomainRefusal::UnsupportedShape)?;
    let literal = if node.semantic_form.as_ref() == "literal" {
        node
    } else if operation_identity(graph, node) == Some("filament.op.numeric.narrow")
        && node.semantic_form.as_ref() == "conversion"
        && &node.semantic_type == element_type
    {
        let source = graph
            .term(node)
            .and_then(application_arguments)
            .and_then(|arguments| arguments.first())
            .and_then(term_target)
            .ok_or(CollectionDomainRefusal::UnsupportedShape)?;
        graph
            .node(&source)
            .filter(|candidate| candidate.semantic_form.as_ref() == "literal")
            .ok_or(CollectionDomainRefusal::UnsupportedShape)?
    } else {
        return Err(CollectionDomainRefusal::UnsupportedShape);
    };
    let Some(CheckedTerm::Literal {
        value_kind: LiteralKind::Integer,
        value,
        ..
    }) = graph.term(literal)
    else {
        return Err(CollectionDomainRefusal::UnsupportedShape);
    };
    let value = value
        .as_str()
        .and_then(|value| value.parse().ok())
        .ok_or(CollectionDomainRefusal::UnsupportedShape)?;
    // Literals outside the admitted element interval remain representable in the claim. The
    // symbolic assumptions constrain slots, while this literal may make the claim falsifiable.
    Ok(value)
}

/// The selected quantifier may be the entire body or a conjunct reached only through `and`
/// nodes. A quantifier under negation, disjunction, implication, or another operation does not
/// represent an independent obligation and must not be asserted on its own.
fn is_top_level_conjunct(
    graph: &CollectionNodeIndex<'_>,
    root: &CheckedNodeId,
    selected: &CheckedNodeId,
) -> bool {
    if root == selected {
        return true;
    }
    let Some(node) = graph.node(root) else {
        return false;
    };
    if operation_identity(graph, node) != Some("filament.op.boolean.and") {
        return false;
    }
    graph
        .term(node)
        .and_then(application_arguments)
        .is_some_and(|arguments| {
            arguments
                .iter()
                .filter_map(term_target)
                .any(|child| is_top_level_conjunct(graph, &child, selected))
        })
}

fn boolean_literal(
    graph: &CollectionNodeIndex<'_>,
    term: &CheckedTerm,
) -> Result<bool, CollectionDomainRefusal> {
    let id = term_target(term).ok_or(CollectionDomainRefusal::UnsupportedShape)?;
    let literal = graph
        .node(&id)
        .filter(|node| node.semantic_form.as_ref() == "literal")
        .ok_or(CollectionDomainRefusal::UnsupportedShape)?;
    let Some(CheckedTerm::Literal {
        value_kind: LiteralKind::Boolean,
        value,
        ..
    }) = graph.term(literal)
    else {
        return Err(CollectionDomainRefusal::UnsupportedShape);
    };
    value
        .as_bool()
        .ok_or(CollectionDomainRefusal::UnsupportedShape)
}

fn depends_on(
    graph: &CollectionNodeIndex<'_>,
    root: &CheckedNodeId,
    selected: &CheckedNodeId,
) -> bool {
    let mut pending = vec![root.clone()];
    let mut seen = std::collections::BTreeSet::new();
    while let Some(current) = pending.pop() {
        if &current == selected {
            return true;
        }
        if !seen.insert(current.clone()) {
            continue;
        }
        if let Some(node) = graph.node(&current) {
            pending.extend(node.dependencies.iter().cloned());
        }
    }
    false
}

fn aggregate_members(term: &CheckedTerm) -> Option<&[CheckedTerm]> {
    match term {
        CheckedTerm::Aggregate { members, .. } => Some(members),
        _ => None,
    }
}

fn binding<'a>(members: &'a [CheckedTerm], name: &str) -> Option<&'a CheckedTerm> {
    members.iter().find_map(|member| match member {
        CheckedTerm::Binding {
            name: actual,
            value,
            ..
        } if actual.as_ref() == name => Some(value.as_ref()),
        _ => None,
    })
}

fn application_arguments(term: &CheckedTerm) -> Option<&[CheckedTerm]> {
    match term {
        CheckedTerm::Application { arguments, .. } => Some(arguments),
        _ => None,
    }
}

fn operation_identity<'a>(
    graph: &CollectionNodeIndex<'a>,
    node: &CheckedSemanticNodeV2,
) -> Option<&'a str> {
    let CheckedTerm::Application { operation, .. } = graph.term(node)? else {
        return None;
    };
    operation.identity()
}

fn term_target(term: &CheckedTerm) -> Option<CheckedNodeId> {
    match term {
        CheckedTerm::Reference { target } => Some(target.clone()),
        _ => None,
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;

    use filament_contract_model::ApplicationOperator;
    use ix_trace_rs::trace;
    use proptest::{prelude::*, prop_assert_eq, proptest};
    use std::{cell::Cell, cmp::Ordering, rc::Rc};

    fn render_collection_for_test(
        request: &KaniObligationRequest<'_>,
        lowered: &LoweredCollectionClaim,
    ) -> Result<KaniCollectionObligationHarness, UnsupportedObligation> {
        let bounds = filament_exact::Bounds::new(
            crate::kani::abi::SCALAR_HARNESS_LIMITS,
            filament_exact::Cancel::new(),
        );
        let storage =
            filament_exact::StorageBudget::new(filament_exact::StorageClass::Workspace, u64::MAX);
        let labels = node_labels(lowered, &bounds, &storage)
            .expect("small checked fixture labels fit the test owners");
        render_collection(request, lowered, &labels)
    }

    proptest! {
        #[test]
        #[trace("FR-015-AC-96", "TC-025")]
        fn unique_capacity_matches_independent_wide_oracle(
            first in any::<i64>(), second in any::<i64>(), declared_maximum in any::<u64>()
        ) {
            let minimum = first.min(second);
            let maximum = first.max(second);
            let capacity = unique_element_capacity(CollectionElement::Integer { minimum, maximum });
            let ordered_minimum = u128::from((minimum as u64) ^ (1u64 << 63));
            let ordered_maximum = u128::from((maximum as u64) ^ (1u64 << 63));
            let expected = ordered_maximum - ordered_minimum + 1;
            prop_assert_eq!(capacity, expected);
            prop_assert_eq!(
                unique_capacity_exceeded(CollectionElement::Integer { minimum, maximum }, declared_maximum),
                (u128::from(declared_maximum) > expected).then(|| u64::try_from(expected).unwrap())
            );
        }
    }

    #[trace("FR-015-AC-96", "TC-025")]
    #[test]
    fn unique_capacity_includes_the_full_i64_interval() {
        assert_eq!(unique_element_capacity(CollectionElement::Boolean), 2);
        assert_eq!(
            unique_capacity_exceeded(CollectionElement::Boolean, 3),
            Some(2)
        );
        assert_eq!(
            unique_capacity_exceeded(CollectionElement::Boolean, 2),
            None
        );
        assert_eq!(
            unique_element_capacity(CollectionElement::Integer {
                minimum: i64::MIN,
                maximum: i64::MAX,
            }),
            1u128 << 64
        );
        assert_eq!(
            unique_capacity_exceeded(
                CollectionElement::Integer {
                    minimum: i64::MIN,
                    maximum: i64::MAX,
                },
                u64::MAX,
            ),
            None,
            "the full inclusive i64 domain has one more value than u64::MAX",
        );
    }

    #[trace("FR-015-AC-96", "TC-025")]
    #[test]
    fn finite_element_domain_refuses_an_empty_integer_range() {
        let element_type = node("empty-element");
        assert_eq!(
            finite_element_domain(
                &CheckedMemberType::IntRange { lower: 2, upper: 1 },
                &element_type,
            ),
            Err(CollectionDomainRefusal::UnsatisfiableElementDomain),
        );
        assert_eq!(
            finite_element_domain(
                &CheckedMemberType::IntRange { lower: 1, upper: 2 },
                &element_type,
            ),
            Ok(CollectionElementDomain::Integer {
                minimum: 1,
                maximum: 2
            }),
        );
    }

    #[trace("FR-015-AC-96", "FR-015-AC-101", "TC-025")]
    #[test]
    fn capacity_refusal_follows_existing_representation_unwind_and_memory_refusals() {
        let mut claim = base_claim();
        claim.field.as_mut().unwrap().kind = CollectionKindIdentity::OrderedSet;
        claim.field.as_mut().unwrap().element = CollectionElementDomain::Integer {
            minimum: 0,
            maximum: 1,
        };
        let request = |unwind: u32, memory_bytes| KaniObligationRequest {
            ceilings: crate::kani::identity::ProofCeilings {
                memory_bytes: std::num::NonZeroU64::new(memory_bytes).unwrap(),
                wall_clock: std::time::Duration::from_secs(60),
            },
            items: &[],
            unwind: crate::kani::abi::KaniUnwind::Explicit(unwind),
        };
        assert!(matches!(
            render_collection_for_test(&request(2, 1 << 20), &claim),
            Err(UnsupportedObligation::CollectionClaimNotRendered {
                reason: CollectionUnsupportedReason::UnwindBelowCollectionBound { .. },
                ..
            })
        ));
        assert!(matches!(
            render_collection_for_test(&request(8, 16), &claim),
            Err(UnsupportedObligation::CollectionClaimNotRendered {
                reason: CollectionUnsupportedReason::SymbolicDomainExceedsMemoryCeiling { .. },
                ..
            })
        ));
        claim.field.as_mut().unwrap().element = CollectionElementDomain::Integer {
            minimum: i128::from(i64::MAX) + 1,
            maximum: i128::from(i64::MAX) + 1,
        };
        assert!(matches!(
            render_collection_for_test(&request(8, 1 << 20), &claim),
            Err(UnsupportedObligation::CollectionClaimNotRendered {
                reason: CollectionUnsupportedReason::DomainNotRepresentableInI64,
                ..
            })
        ));
    }

    #[derive(Clone)]
    struct CountedKey {
        value: usize,
        comparisons: Rc<Cell<usize>>,
    }

    impl PartialEq for CountedKey {
        fn eq(&self, other: &Self) -> bool {
            self.cmp(other) == Ordering::Equal
        }
    }

    impl Eq for CountedKey {}

    impl PartialOrd for CountedKey {
        fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
            Some(self.cmp(other))
        }
    }

    impl Ord for CountedKey {
        fn cmp(&self, other: &Self) -> Ordering {
            self.comparisons.set(self.comparisons.get() + 1);
            self.value.cmp(&other.value)
        }
    }

    fn assert_collection_index_lookup_avoids_full_graph_walk() {
        let comparisons = Rc::new(Cell::new(0));
        let key = |value| CountedKey {
            value,
            comparisons: Rc::clone(&comparisons),
        };
        let mut index = FirstMatchIndex::new();
        for value in 0..128 {
            index.insert_first(key(value), value);
        }
        index.insert_first(key(127), 999);
        comparisons.set(0);
        for _ in 0..3 {
            assert_eq!(index.get(&key(127)), Some(&127), "first entry wins");
        }
        assert!(
            comparisons.get() < 128,
            "three lookups must avoid K*R comparisons; saw {} for K=3 R=128",
            comparisons.get(),
        );
    }

    fn assert_collection_graph_reuses_one_ordered_walk() {
        COLLECTION_NODE_INDEX_BUILD_COUNT.with(|count| count.set(0));
        let checked_node = |digit: &str| -> CheckedSemanticNodeV2 {
            CheckedSemanticNodeV2 {
                node_id: node(digit),
                schema_version: "filament.checked-semantic-graph/v2".into(),
                node_tag: "expression".into(),
                semantic_form: "literal".into(),
                semantic_type: node("3"),
                dependencies: Vec::new(),
                occurrences: Vec::new(),
                recursion_group: None,
                declaration: None,
                owner: None,
                owner_model: None,
                check_mode: None,
                body: CheckedTerm::Literal {
                    type_id: node("3"),
                    value_kind: LiteralKind::Boolean,
                    value: filament_contract_model::CheckedJson::from_serializable(
                        &serde_json::json!(true),
                    )
                    .expect("checked json literal"),
                },
            }
        };
        let preceding = checked_node("1");
        let selected = checked_node("2");
        let duplicate = checked_node("2");
        let visited = Cell::new(0usize);
        let nodes = std::iter::repeat_n(&preceding, 126).chain([&selected, &duplicate]);
        let graph =
            CollectionNodeIndex::from_nodes(nodes.inspect(|_| visited.set(visited.get() + 1)));
        COLLECTION_NODE_INDEX_BUILD_COUNT.with(|count| {
            assert_eq!(count.get(), 1, "the graph index was built once");
        });
        for _ in 0..3 {
            let found = graph.node(&selected.node_id);
            assert!(std::ptr::eq(found.expect("selected node"), &selected));
        }
        assert_eq!(visited.get(), 128, "one request graph construction");
        COLLECTION_NODE_INDEX_BUILD_COUNT.with(|count| {
            assert_eq!(count.get(), 1, "K lookups must reuse the same graph index");
        });
        assert!(
            std::ptr::eq(
                graph.node(&selected.node_id).expect("declaration"),
                &selected,
            ),
            "declaration lookup retains the first graph entry"
        );
        assert!(
            graph.node(&node("absent")).is_none(),
            "missing node remains missing"
        );
    }

    #[test]
    fn collection_symbols_are_bounded_and_stable_per_full_identity() {
        let identity = ("package-a", "function-a", "quantifier-a", "domain-a");
        let first = collection_symbol_digest(&identity).expect("canonical identity digest");
        let same = collection_symbol_digest(&identity).expect("same canonical identity");
        let changed_package =
            collection_symbol_digest(&("package-b", "function-a", "quantifier-a", "domain-a"))
                .expect("changed package identity");
        let changed_subject =
            collection_symbol_digest(&("package-a", "function-b", "quantifier-a", "domain-a"))
                .expect("changed subject identity");
        let changed_domain =
            collection_symbol_digest(&("package-a", "function-a", "quantifier-a", "domain-b"))
                .expect("changed domain identity");
        assert_eq!(first, same);
        assert_ne!(first, changed_package);
        assert_ne!(first, changed_subject);
        assert_ne!(first, changed_domain);
        assert_ne!(
            collection_harness_symbols(&first),
            collection_harness_symbols(&changed_package)
        );
        assert_ne!(
            collection_harness_symbols(&first),
            collection_harness_symbols(&changed_subject)
        );
        assert_ne!(
            collection_harness_symbols(&first),
            collection_harness_symbols(&changed_domain)
        );

        let (module, harness) = collection_harness_symbols(&first);
        assert!(module.len() <= 255, "module filename component: {module}");
        assert!(
            harness.len() <= 255,
            "harness filename component: {harness}"
        );
        assert!(format!("{module}::{harness}").len() <= 255);
    }

    fn node(label: &str) -> CheckedNodeId {
        CheckedNodeId {
            package: "collection-test".into(),
            path: vec![filament_contract_model::CheckedNodePathSegment::Name(
                label.into(),
            )],
            ordinal: 0,
        }
    }

    fn package(name: &str) -> ContractSourceV1 {
        ContractSourceV1 {
            name: name.into(),
            lock: filament_contract_model::CheckedPackageLockV2 {
                sources: Vec::new(),
                edition: filament_contract_model::CheckedSelection {
                    role: filament_contract_model::CheckedSelectionRole::Edition,
                    definition: filament_contract_model::CheckedArtifactRef {
                        authority: "test".into(),
                        identity: "edition".into(),
                    },
                },
                profile_selections: Vec::new(),
                definition_selections: Vec::new(),
                required_features: Vec::new(),
                dependency_selections: Vec::new(),
                dependency_clock_selections: None,
                refinement_internals: None,
            },
        }
    }

    fn base_claim() -> LoweredCollectionClaim {
        LoweredCollectionClaim {
            dependencies: ProofDependencySnapshot::default(),
            package: package("package-a"),
            operation: None,
            field: Some(CollectionFieldDomain {
                function: node("function"),
                quantifier: node("quantifier"),
                declaration: node("declaration"),
                field_name: "items".to_owned(),
                projection: node("projection"),
                minimum_length: 0,
                maximum_length: 3,
                kind: CollectionKindIdentity::Sequence,
                element: CollectionElementDomain::Integer {
                    minimum: 0,
                    maximum: 9,
                },
                element_type: node("element-type"),
                quantifier_operation: "filament.op.collection.forall".to_owned(),
                predicate: CollectionPredicateIdentity::IntegerGreaterOrEqual { threshold: 0 },
                predicate_id: node("predicate"),
            }),
        }
    }

    fn rendered_module(claim: &LoweredCollectionClaim, unwind: u32, memory_bytes: u64) -> String {
        let request = KaniObligationRequest {
            ceilings: crate::kani::identity::ProofCeilings {
                memory_bytes: std::num::NonZeroU64::new(memory_bytes).expect("nonzero"),
                wall_clock: std::time::Duration::from_secs(60),
            },
            items: &[],
            unwind: crate::kani::abi::KaniUnwind::Explicit(unwind),
        };
        render_collection_for_test(&request, claim)
            .expect("the base collection renders")
            .identity
            .module_symbol
            .to_string()
    }

    /// Every component of a collection's semantic identity changes the rendered Rust path, so two
    /// claims that differ only in one component never share a harness. Each variant below
    /// differs from the base in exactly one field of the identity preimage, holding the package,
    /// ids and ceilings constant where the field is not the one varied: a field dropped
    /// from the preimage makes its row fail.
    #[trace("FR-015-AC-100", "TC-025")]
    #[test]
    fn every_identity_component_changes_the_rendered_harness_path() {
        // The same collection implementation keeps first-match graph identity and bounded
        // lookup work while rendering the harness identities asserted below.
        assert_collection_index_lookup_avoids_full_graph_walk();
        assert_collection_graph_reuses_one_ordered_walk();

        const MEMORY: u64 = 1 << 30;
        let base = base_claim();
        let original = rendered_module(&base, 8, MEMORY);
        assert_eq!(
            original,
            rendered_module(&base, 8, MEMORY),
            "the path is deterministic"
        );
        type Change = fn(&mut LoweredCollectionClaim);
        let claim_changes: [(&str, Change); 15] = [
            ("package name", |c| c.package.name = "package-b".into()),
            ("package lock", |c| {
                c.package.lock.edition.definition.identity = "other-edition".into()
            }),
            ("function", |c| {
                c.field.as_mut().unwrap().function = node("other-function")
            }),
            ("quantifier", |c| {
                c.field.as_mut().unwrap().quantifier = node("other-quantifier")
            }),
            ("declaration", |c| {
                c.field.as_mut().unwrap().declaration = node("other-declaration")
            }),
            ("field name", |c| {
                c.field.as_mut().unwrap().field_name = "other".into()
            }),
            ("projection", |c| {
                c.field.as_mut().unwrap().projection = node("other-projection")
            }),
            ("minimum length", |c| {
                c.field.as_mut().unwrap().minimum_length = 1
            }),
            ("maximum length", |c| {
                c.field.as_mut().unwrap().maximum_length = 4
            }),
            ("collection kind", |c| {
                c.field.as_mut().unwrap().kind = CollectionKindIdentity::OrderedSet
            }),
            ("element domain", |c| {
                c.field.as_mut().unwrap().element = CollectionElementDomain::Integer {
                    minimum: 0,
                    maximum: 10,
                }
            }),
            ("element type", |c| {
                c.field.as_mut().unwrap().element_type = node("other-element")
            }),
            ("quantifier operation", |c| {
                c.field.as_mut().unwrap().quantifier_operation =
                    "filament.op.collection.exists".into()
            }),
            ("predicate", |c| {
                c.field.as_mut().unwrap().predicate =
                    CollectionPredicateIdentity::IntegerGreaterOrEqual { threshold: 1 }
            }),
            ("predicate id", |c| {
                c.field.as_mut().unwrap().predicate_id = node("other-predicate")
            }),
        ];
        for (name, change) in claim_changes {
            let mut changed = base_claim();
            change(&mut changed);
            assert_ne!(
                original,
                rendered_module(&changed, 8, MEMORY),
                "{name} is part of the harness identity"
            );
        }
        assert_ne!(original, rendered_module(&base, 9, MEMORY));
        assert_ne!(original, rendered_module(&base, 8, MEMORY / 2));
    }

    #[test]
    fn truncated_symbol_collision_is_detected_against_full_identity() {
        let shared_module = "kob_collection_0123456789abcdef0123";
        let shared_harness = "prove_collection_0123456789abcdef0123";
        assert!(collection_symbols_conflict(
            shared_module,
            shared_harness,
            &("package-a", "function-a", "quantifier-a"),
            shared_module,
            shared_harness,
            &("package-a", "function-b", "quantifier-a"),
        ));
        assert!(!collection_symbols_conflict(
            shared_module,
            shared_harness,
            &("package-a", "function-a", "quantifier-a"),
            shared_module,
            shared_harness,
            &("package-a", "function-a", "quantifier-a"),
        ));
        assert!(!collection_symbols_conflict(
            shared_module,
            shared_harness,
            &("package-a", "function-a", "quantifier-a"),
            "kob_collection_other",
            "prove_collection_other",
            &("package-a", "function-b", "quantifier-a"),
        ));
    }

    #[trace("FR-015-AC-101", "TC-025")]
    #[test]
    fn domain_representability_failures_keep_the_typed_reason() {
        let node_id = serde_json::from_value(serde_json::json!({
            "package": "test-package", "path": ["test-node"], "ordinal": 0,
        }))
        .expect("structural node id");
        assert!(matches!(
            collection_i64(i128::from(i64::MAX) + 1, &node_id),
            Err(UnsupportedObligation::CollectionClaimNotRendered {
                node_id: rejected,
                reason: crate::kani::generate::outcome::CollectionUnsupportedReason::DomainNotRepresentableInI64,
            }) if rejected == node_id
        ));
        if usize::BITS < 64 {
            assert!(matches!(
                collection_array_length(u64::from(u32::MAX) + 1, &node_id),
                Err(UnsupportedObligation::CollectionClaimNotRendered {
                    node_id: rejected,
                    reason: crate::kani::generate::outcome::CollectionUnsupportedReason::DomainNotRepresentableInHarness,
                }) if rejected == node_id
            ));
        }
    }

    #[trace("FR-015-AC-101", "TC-025")]
    #[test]
    fn rendering_refuses_an_unrepresentable_element_domain_without_a_harness() {
        let mut claim = base_claim();
        claim.field.as_mut().unwrap().element = CollectionElementDomain::Integer {
            minimum: 0,
            maximum: i128::from(i64::MAX) + 1,
        };
        let request = KaniObligationRequest {
            ceilings: crate::kani::identity::ProofCeilings {
                memory_bytes: std::num::NonZeroU64::new(1 << 30).unwrap(),
                wall_clock: std::time::Duration::from_secs(60),
            },
            items: &[],
            unwind: crate::kani::abi::KaniUnwind::Explicit(8),
        };
        assert!(matches!(
            render_collection_for_test(&request, &claim),
            Err(UnsupportedObligation::CollectionClaimNotRendered {
                node_id,
                reason: CollectionUnsupportedReason::DomainNotRepresentableInI64,
            }) if node_id == claim.field.as_mut().unwrap().quantifier
        ));
    }

    /// The generator-origin seal of a collection harness covers both option vectors: changing
    /// only the recorded witness vector, or only the proof vector, breaks it (FR-015-AC-9).
    #[trace("FR-015-AC-9", "TC-025")]
    #[test]
    fn a_collection_harness_seal_covers_the_witness_vector() {
        let request = KaniObligationRequest {
            ceilings: crate::kani::identity::ProofCeilings {
                memory_bytes: std::num::NonZeroU64::new(1 << 30).unwrap(),
                wall_clock: std::time::Duration::from_secs(60),
            },
            items: &[],
            unwind: crate::kani::abi::KaniUnwind::Explicit(8),
        };
        let harness = render_collection_for_test(&request, &base_claim())
            .expect("the base collection renders");
        assert!(harness.has_valid_provenance());
        assert_ne!(harness.identity.options, harness.identity.witness_options);
        let mut witness = harness.clone();
        witness.identity.witness_options.push("--extra".to_owned());
        assert!(!witness.has_valid_provenance(), "witness vector");
        let mut proof = harness.clone();
        proof.identity.options.push("--extra".to_owned());
        assert!(!proof.has_valid_provenance(), "proof vector");
    }

    /// A quantity conversion is not a `binary` expression, so the collection predicate reader
    /// refuses it as an unsupported shape before reading an operand.
    #[trace("FR-014-AC-2", "TC-024")]
    #[test]
    fn a_quantity_conversion_predicate_is_an_unsupported_shape() {
        let term = |operator, identity| CheckedTerm::Application {
            temporal_profile: None,
            operator,
            operation: serde_json::from_value(serde_json::json!({"identity": identity}))
                .expect("fixture operation"),
            result_type: node("2"),
            arguments: Vec::new(),
        };
        let expression = |form: &str, body: CheckedTerm| CheckedSemanticNodeV2 {
            node_id: node("1"),
            schema_version: "filament.checked-semantic-graph/v2".into(),
            node_tag: "expression".into(),
            semantic_form: form.into(),
            semantic_type: node("2"),
            dependencies: Vec::new(),
            occurrences: Vec::new(),
            recursion_group: None,
            declaration: None,
            owner: None,
            owner_model: None,
            check_mode: None,
            body,
        };
        let conversion = term(ApplicationOperator::Convert, "filament.op.quantity.convert");
        let binary = term(ApplicationOperator::Binary, "filament.op.integer.ge");
        assert_eq!(
            binary_predicate_operation(
                &expression("conversion", conversion.clone()),
                Some(&conversion),
            ),
            Err(CollectionDomainRefusal::UnsupportedShape)
        );
        assert_eq!(
            binary_predicate_operation(&expression("binary", binary.clone()), Some(&binary),),
            Ok("filament.op.integer.ge")
        );
    }

    #[trace("FR-015-AC-101", "TC-025")]
    #[test]
    fn a_declaration_without_listable_fields_or_the_selected_field_is_field_not_admitted() {
        use filament_contract_model::CheckedModelFieldsError;
        let table = vec!["items", "flags"];
        fn lookup<'a>(
            name: &'static str,
        ) -> impl FnOnce(&'a Vec<&'static str>) -> Option<&'a &'static str> {
            move |fields| fields.iter().find(|field| **field == name)
        }
        assert_eq!(
            declared_field(Ok::<_, ()>(&table), lookup("flags")),
            Ok(&"flags")
        );
        for error in [
            CheckedModelFieldsError::UnknownNode,
            CheckedModelFieldsError::NotModelObjectType,
            CheckedModelFieldsError::AmbiguousField("items".into()),
            CheckedModelFieldsError::MissingDeclaringNode {
                field_identity: "Base/items".into(),
            },
            CheckedModelFieldsError::AmbiguousDeclaringNode {
                field_identity: "Base/items".into(),
            },
        ] {
            assert_eq!(
                declared_field(Err::<&Vec<&'static str>, _>(error), lookup("items")),
                Err(CollectionDomainRefusal::FieldNotAdmitted)
            );
        }
        assert_eq!(
            declared_field(Ok::<_, ()>(&table), lookup("missing")),
            Err(CollectionDomainRefusal::FieldNotAdmitted)
        );
    }

    #[test]
    fn unresolved_projection_declaration_is_field_not_admitted() {
        let graph = CollectionNodeIndex::from_nodes(std::iter::empty());
        assert_eq!(
            admitted_declaration(
                &graph,
                &serde_json::from_value(serde_json::json!({
                    "package": "test-package", "path": ["missing-declaration"], "ordinal": 0,
                }))
                .expect("structural node id"),
            ),
            Err(CollectionDomainRefusal::FieldNotAdmitted),
        );
    }
}
