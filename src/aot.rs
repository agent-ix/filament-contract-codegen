// SPDX-License-Identifier: AGPL-3.0-or-later
//! Same-run AOT capability negotiation and source-bound translation metadata.
//!
//! The prepared metadata describes the static sites available to the owning
//! executor. It does not run a child process or allocate logical grants.

use std::collections::{BTreeMap, BTreeSet, VecDeque};

use filament_contract_model::{
    BoundedDomainForm, CheckedJson, CheckedNodeId, CheckedNodeKind, CheckedOccurrenceRole,
    CheckedPackageV2, CheckedSemanticNodeV2, CheckedSourceMapEntry, CheckedTerm,
    ContractFeatureRecordV1, ContractPackageV1, ContractReachedClosureV1, ContractReachedNodeV1,
    ContractRootViewError, ContractRootViewV1, ContractSourceKeyV1, ContractSourceV1,
    ExpressionForm, FunctionForm, ScalarTypeForm, ValueForm,
};
use fsl_eval::execution::{PrepareFailure, PrepareMeter};
use ix_trace_rs::implements;
use serde::Serialize;

use crate::core::artifact::Artifact;
use crate::core::canonical::{artifact_json, ArtifactJsonRecord};

const ACCOUNTING_IDENTITY: &str = "filament.value.accounting/v2";
const METADATA_FORMAT: &str = "filament.codegen.aot-translation/v1";
const CHECKPOINT_FORMAT: &str = "filament.codegen.aot-checkpoints/v1";

/// Opaque ABI identity supplied by the owner for the admitted same-run package.
/// Codegen compares and retains the value without interpreting its bytes.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct PackageAbi(Box<[u8]>);

impl PackageAbi {
    /// Bind an owner-supplied opaque value to the preparation boundary.
    pub fn from_owner(value: impl Into<Box<[u8]>>) -> Option<Self> {
        let value = value.into();
        (!value.is_empty()).then_some(Self(value))
    }
}

/// Explicit already selected producer and target identities for artifact attribution.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct ProducerIdentity {
    /// Generator implementation identity.
    pub generator: String,
    /// Caller-selected toolchain identity including its build inputs.
    pub toolchain: String,
    /// Caller-selected compilation target.
    pub target: String,
}

/// The paired original checked source and admitted IR lowering for a package.
#[derive(Clone, Copy)]
pub struct AdmittedInput<'a> {
    /// Original admitted package, used only for provenance and dependency identity.
    pub source: &'a CheckedPackageV2,
    /// Admitted IR package, the source of translated meaning.
    pub lowered: &'a ContractPackageV1,
}

/// One same-run preparation request with the ABI from its owning seam.
#[derive(Clone, Copy)]
pub struct PreparationRequest<'a> {
    /// Primary admitted package.
    pub primary: AdmittedInput<'a>,
    /// Lowered selected dependency packages available for transitive calls.
    pub dependencies: &'a [AdmittedInput<'a>],
    /// Exact source-frame entry keys selected for preparation.
    pub entries: &'a [CheckedNodeId],
    /// Authoritative package ABI supplied by the owner.
    pub abi: &'a PackageAbi,
    /// Explicit producer inputs supplied by the owner.
    pub producer: &'a ProducerIdentity,
}

/// One axis of an exact capability tuple.
#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd, Serialize)]
#[serde(tag = "kind", content = "value", rename_all = "kebab-case")]
pub enum Axis<T> {
    /// No value occupies this axis for the admitted form.
    NotApplicable,
    /// The exact value on this axis.
    Value(T),
}

/// A supported checked form, exact resolved type and operation, as one tuple.
#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd, Serialize)]
pub struct CapabilityTuple {
    /// Source form family and form in their admitted wire spelling.
    pub form: String,
    /// Resolved structural semantic type key.
    pub semantic_type: Axis<CheckedNodeId>,
    /// Exact admitted operation identity.
    pub operation: Axis<String>,
}

/// Exact package-relative source occurrence. The package index addresses the
/// binding's authenticated dependency closure in lock traversal order.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct SourceOccurrence {
    /// Position of the owning checked package in the closure.
    pub package_index: usize,
    /// Original array position of this row in the owning FR-322 source map.
    pub source_map_index: usize,
    /// Original occurrence key and its original checked source regions.
    pub occurrence: CheckedSourceMapEntry,
}

/// First unsupported tuple encountered in reference callee and source order.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct UnsupportedConstruct {
    /// The exact unsupported tuple.
    pub tuple: CapabilityTuple,
    /// Authenticated source occurrence of that tuple.
    pub occurrence: SourceOccurrence,
}

/// Entry-specific capability declaration. Tuples identify combinations, not
/// independent sets of forms, types, and operations.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct CapabilityDeclaration {
    /// Exact FR-330 source identity.
    pub package: ContractSourceV1,
    /// Exact resolved source entry key.
    pub entry: CheckedNodeId,
    /// Logical accounting contract carried in the declaration.
    pub accounting_identity: String,
    /// Qualified tuples reached by this entry.
    pub tuples: Vec<CapabilityTuple>,
}

/// Inputs joined to each AOT translation and checkpoint map.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct ArtifactBinding {
    /// Primary package source and dependency closure, in admitted lock order.
    pub closure: Vec<ContractSourceV1>,
    /// Exact entry and its capability declaration.
    pub declaration: CapabilityDeclaration,
    /// Same-run owner ABI.
    pub abi: PackageAbi,
    /// Caller-selected producer and target inputs.
    pub producer: ProducerIdentity,
}

/// A static event family whose location the executor may use when it enters
/// an accounting checkpoint. Scalar spans can start at eligible checked visits.
/// Actual span placement and runtime ordinals belong to execution.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum StaticCheckpointFamily {
    /// Function call event at a checked application occurrence.
    FunctionCall,
    /// Eligible scalar span location in the checked evaluation order.
    Span,
}

/// One static source-bound checkpoint site.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct Checkpoint {
    /// Logical event family.
    pub family: StaticCheckpointFamily,
    /// Exact checked source occurrence and original array position.
    pub occurrence: SourceOccurrence,
}

/// Checkpoint metadata that accompanies the translation of one entry.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct CheckpointMap {
    /// Exact checkpoint format identity.
    pub format: String,
    /// Bindings shared with the corresponding translated artifact.
    pub binding: ArtifactBinding,
    /// All static eligible sites for this entry.
    pub sites: Vec<Checkpoint>,
}
impl ArtifactJsonRecord for CheckpointMap {}

/// One lowered node in the deterministic AOT translation input.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct TranslationNode {
    /// Package whose lowered meaning supplies this node.
    pub package_index: usize,
    /// The admitted typed node, with its identity in the owning IR graph.
    pub node: CheckedSemanticNodeV2<CheckedJson>,
    /// Its resolved structural key, independent of the IR graph indexes.
    pub structural_key: CheckedNodeId,
    /// Source correspondence in the admitted per-node group order.
    pub source_occurrences: Vec<SourceOccurrence>,
}

/// One generated translation input for the owner of the AOT executor.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct TranslationMetadata {
    /// Exact metadata format identity.
    pub format: String,
    /// Inputs to which all bytes and checkpoints are bound.
    pub binding: ArtifactBinding,
    /// Qualified reached nodes in stable per-entry order.
    pub nodes: Vec<TranslationNode>,
}
impl ArtifactJsonRecord for TranslationMetadata {}

/// Why a prepared entry cannot release its translation data.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ReleaseRefusal {
    /// Invalid metadata format or accounting identity.
    Format,
    /// The owner supplied a different package ABI.
    Abi,
    /// Package, entry, declaration, or producer inputs differ.
    Binding,
    /// The complete artifact bytes differ.
    Artifact,
    /// The complete checkpoint map bytes differ.
    Checkpoints,
}

/// A prepared entry retaining the expected immutable artifact and checkpoint map.
#[derive(Debug)]
pub struct PreparedEntry {
    metadata: TranslationMetadata,
    checkpoints: CheckpointMap,
    artifact: Artifact,
    map_artifact: Artifact,
}

impl PreparedEntry {
    /// The entry's typed translation metadata.
    pub fn metadata(&self) -> &TranslationMetadata {
        &self.metadata
    }

    /// The entry's typed checkpoint locations.
    pub fn checkpoints(&self) -> &CheckpointMap {
        &self.checkpoints
    }

    /// The generated translation metadata artifact bytes.
    pub fn artifact(&self) -> &Artifact {
        &self.artifact
    }

    /// The generated checkpoint map artifact bytes.
    pub fn map_artifact(&self) -> &Artifact {
        &self.map_artifact
    }

    /// Authenticate the complete metadata and checkpoint set before release.
    /// The caller supplies the authoritative expected ABI again at this boundary.
    #[implements("FR-060-AC-3")]
    pub fn admit_release(
        &self,
        owner_abi: &PackageAbi,
        metadata: &TranslationMetadata,
        checkpoints: &CheckpointMap,
    ) -> Result<(), ReleaseRefusal> {
        if metadata.format != METADATA_FORMAT
            || checkpoints.format != CHECKPOINT_FORMAT
            || metadata.binding.declaration.accounting_identity != ACCOUNTING_IDENTITY
            || checkpoints.binding.declaration.accounting_identity != ACCOUNTING_IDENTITY
        {
            return Err(ReleaseRefusal::Format);
        }
        if owner_abi != &self.metadata.binding.abi
            || owner_abi != &metadata.binding.abi
            || owner_abi != &checkpoints.binding.abi
        {
            return Err(ReleaseRefusal::Abi);
        }
        if metadata.binding != self.metadata.binding || checkpoints.binding != self.metadata.binding
        {
            return Err(ReleaseRefusal::Binding);
        }
        if metadata != &self.metadata {
            return Err(ReleaseRefusal::Artifact);
        }
        if checkpoints != &self.checkpoints {
            return Err(ReleaseRefusal::Checkpoints);
        }
        Ok(())
    }
}

/// Per-entry result of AOT negotiation and translation metadata generation.
#[derive(Debug)]
pub enum EntryOutcome {
    /// A fully qualified entry and its deterministic translation inputs.
    Supported(Box<PreparedEntry>),
    /// An unsupported construct, with no artifact or checkpoints.
    Unsupported(UnsupportedConstruct),
    /// The exact typed FR-330 refusal from the owning reader/lowering.
    LoweringRefused(Box<ContractFeatureRecordV1>),
}

/// Whole-preparation refusal. No partial entry collection escapes this result.
#[derive(Debug)]
pub enum PreparationError {
    /// The original and lowered package identities or selected dependencies do not join.
    PackageCorrespondence,
    /// A requested lowered root or a required dependent lowering is absent.
    MissingLoweredEntry(CheckedNodeId),
    /// The FR-330 reached closure query refused.
    ReachedClosure(ContractRootViewError),
    /// An exact source-map row does not join unambiguously to the original package.
    OccurrenceCorrespondence(CheckedNodeId),
    /// An admitted node or term is absent in its reached closure.
    InconsistentClosure(CheckedNodeId),
    /// The owner preparation controls stopped the whole generation.
    Prepare(PrepareFailure),
    /// A typed artifact could not be encoded.
    Encoding(crate::core::canonical::ArtifactJsonError),
}

impl From<PrepareFailure> for PreparationError {
    fn from(value: PrepareFailure) -> Self {
        Self::Prepare(value)
    }
}

struct PackageClosure<'a> {
    sources: Vec<&'a CheckedPackageV2>,
    lowered: Vec<Option<&'a ContractPackageV1>>,
    identity: Vec<ContractSourceV1>,
    // Dependency selection labels are scoped to their admitted parent.
    dependency_indices: BTreeMap<(usize, String), usize>,
    provenance: Vec<Option<ProvenanceIndex<'a>>>,
}

type OccurrenceRows<'a> =
    BTreeMap<(CheckedOccurrenceRole, u64), (usize, &'a CheckedSourceMapEntry)>;

struct ProvenanceIndex<'a> {
    source_keys: BTreeMap<&'a CheckedNodeId, ContractSourceKeyV1>,
    rows: BTreeMap<&'a CheckedNodeId, OccurrenceRows<'a>>,
}

impl<'a> ProvenanceIndex<'a> {
    fn new(
        input: AdmittedInput<'a>,
        meter: &mut PrepareMeter<'_>,
    ) -> Result<Self, PreparationError> {
        let mut source_keys = BTreeMap::new();
        for (index, key) in input.lowered.wire().source_keys.iter().enumerate() {
            meter.charge_block(0)?;
            let resolved = input
                .lowered
                .source_key_at(index)
                .ok_or_else(|| PreparationError::OccurrenceCorrespondence(key.clone()))?;
            if source_keys.insert(key, resolved).is_some() {
                return Err(PreparationError::OccurrenceCorrespondence(key.clone()));
            }
        }
        let mut rows: BTreeMap<_, OccurrenceRows<'a>> = BTreeMap::new();
        for (index, occurrence) in input.source.source_map().iter().enumerate() {
            meter.charge_block(0)?;
            let key = input
                .source
                .structural_key(&occurrence.node_id)
                .ok_or_else(|| {
                    PreparationError::OccurrenceCorrespondence(occurrence.node_id.clone())
                })?;
            if rows
                .entry(key)
                .or_default()
                .insert(
                    (occurrence.role.clone(), occurrence.ordinal),
                    (index, occurrence),
                )
                .is_some()
            {
                return Err(PreparationError::OccurrenceCorrespondence(key.clone()));
            }
        }
        Ok(Self { source_keys, rows })
    }
}

fn source_identity(source: &CheckedPackageV2) -> ContractSourceV1 {
    ContractSourceV1 {
        name: source.name().into(),
        lock: source.lock().clone(),
    }
}

impl<'a> PackageClosure<'a> {
    fn new(
        request: &PreparationRequest<'a>,
        meter: &mut PrepareMeter<'_>,
    ) -> Result<Self, PreparationError> {
        let mut closure = Self {
            sources: Vec::new(),
            lowered: Vec::new(),
            identity: Vec::new(),
            dependency_indices: BTreeMap::new(),
            provenance: Vec::new(),
        };
        // A stack visits each dependency's subtree before its next sibling.
        let mut pending = vec![(None, request.primary.source)];
        while let Some((parent, source)) = pending.pop() {
            meter.charge_block(0)?;
            let identity = source_identity(source);
            let existing = closure.identity.iter().position(|item| item == &identity);
            let index = existing.unwrap_or(closure.identity.len());
            if let Some((parent_index, label)) = parent {
                if closure
                    .dependency_indices
                    .insert((parent_index, label), index)
                    .is_some()
                {
                    return Err(PreparationError::PackageCorrespondence);
                }
            }
            if existing.is_some() {
                if closure.sources[index] != source {
                    return Err(PreparationError::PackageCorrespondence);
                }
                continue;
            }
            closure.sources.push(source);
            closure.identity.push(identity);
            let dependencies = source.direct_dependencies();
            let selections = &source.lock().dependency_selections;
            if dependencies.len() != selections.len() {
                return Err(PreparationError::PackageCorrespondence);
            }
            let children: Vec<_> = selections.iter().zip(dependencies).collect();
            for (selection, child) in children.into_iter().rev() {
                pending.push((Some((index, selection.identity.to_string())), child));
            }
        }
        closure.lowered.resize(closure.sources.len(), None);
        closure
            .provenance
            .resize_with(closure.sources.len(), || None);
        for input in std::iter::once(&request.primary).chain(request.dependencies) {
            meter.charge_block(0)?;
            let Some(index) = closure
                .sources
                .iter()
                .position(|source| *source == input.source)
            else {
                return Err(PreparationError::PackageCorrespondence);
            };
            if input.lowered.wire().package.source != closure.identity[index]
                || closure.lowered[index].replace(input.lowered).is_some()
            {
                return Err(PreparationError::PackageCorrespondence);
            }
            closure.provenance[index] = Some(ProvenanceIndex::new(*input, meter)?);
        }
        Ok(closure)
    }

    fn reached(
        &self,
        index: usize,
        key: &CheckedNodeId,
    ) -> Result<ContractRootViewV1<'a>, PreparationError> {
        let package = self.lowered[index]
            .ok_or_else(|| PreparationError::MissingLoweredEntry(key.clone()))?;
        let source_key = ContractSourceKeyV1::from_v2_request(self.sources[index], key)
            .ok_or_else(|| PreparationError::MissingLoweredEntry(key.clone()))?;
        package
            .reached_closure(&source_key)
            .map_err(PreparationError::ReachedClosure)
    }

    fn occurrences(
        &self,
        index: usize,
        reached: &ContractReachedNodeV1<'_>,
    ) -> Result<Vec<SourceOccurrence>, PreparationError> {
        let provenance = self.provenance[index]
            .as_ref()
            .ok_or(PreparationError::PackageCorrespondence)?;
        let rows = provenance.rows.get(&reached.structural_key);
        let mut joined = Vec::new();
        let mut used = BTreeSet::new();
        for row in reached.sources {
            if provenance
                .source_keys
                .get(&row.node_id)
                .map(ContractSourceKeyV1::structural_key)
                != Some(&reached.structural_key)
            {
                return Err(PreparationError::OccurrenceCorrespondence(
                    reached.structural_key.clone(),
                ));
            }
            let Some(&(source_map_index, occurrence)) =
                rows.and_then(|rows| rows.get(&(row.role.clone(), row.ordinal)))
            else {
                return Err(PreparationError::OccurrenceCorrespondence(
                    reached.structural_key.clone(),
                ));
            };
            if occurrence.regions != row.regions
                || occurrence.temporal_intervals != row.temporal_intervals
                || !used.insert(source_map_index)
            {
                return Err(PreparationError::OccurrenceCorrespondence(
                    reached.structural_key.clone(),
                ));
            }
            joined.push(SourceOccurrence {
                package_index: index,
                source_map_index,
                occurrence: occurrence.clone(),
            });
        }
        // Require the exact group, including every distinct original occurrence.
        let original_count = rows.map_or(0, BTreeMap::len);
        if joined.len() != original_count {
            return Err(PreparationError::OccurrenceCorrespondence(
                reached.structural_key.clone(),
            ));
        }
        Ok(joined)
    }
}

struct QualifiedNode<'a> {
    reached: &'a ContractReachedNodeV1<'a>,
    occurrences: Vec<SourceOccurrence>,
    tuple: CapabilityTuple,
    supported: bool,
    callee: Option<CallTarget>,
}

fn scalar_type(kind: CheckedNodeKind) -> bool {
    matches!(
        kind,
        CheckedNodeKind::ScalarType(ScalarTypeForm::Boolean | ScalarTypeForm::Integer)
            | CheckedNodeKind::BoundedDomain(BoundedDomainForm::IntegerRange)
    )
}

fn integer_type(kind: CheckedNodeKind) -> bool {
    matches!(
        kind,
        CheckedNodeKind::ScalarType(ScalarTypeForm::Integer)
            | CheckedNodeKind::BoundedDomain(BoundedDomainForm::IntegerRange)
    )
}

fn argument_type<'a>(
    argument: &'a CheckedTerm,
    members: &BTreeMap<&CheckedNodeId, &'a ContractReachedNodeV1<'a>>,
) -> Option<CheckedNodeKind> {
    let type_id = match argument {
        CheckedTerm::Literal { type_id, .. } => type_id,
        CheckedTerm::Application { result_type, .. } => result_type,
        CheckedTerm::Reference { target } => &members.get(target)?.node.semantic_type,
        _ => return None,
    };
    Some(members.get(type_id)?.kind)
}

fn qualify<'a>(
    reached: &'a ContractReachedNodeV1<'a>,
    term: &CheckedTerm,
    members: &BTreeMap<&CheckedNodeId, &'a ContractReachedNodeV1<'a>>,
    occurrences: Vec<SourceOccurrence>,
) -> QualifiedNode<'a> {
    let semantic_type = members.get(&reached.node.semantic_type);
    let operation = match term {
        CheckedTerm::Application { operation, .. } => operation.identity(),
        _ => None,
    };
    let tuple = CapabilityTuple {
        form: format!("{}.{}", reached.node.node_tag, reached.kind.form_wire()),
        semantic_type: semantic_type.map_or(Axis::NotApplicable, |node| {
            Axis::Value(node.structural_key.clone())
        }),
        operation: operation.map_or(Axis::NotApplicable, |identity| {
            Axis::Value(identity.to_owned())
        }),
    };
    let scalar = semantic_type.is_some_and(|node| scalar_type(node.kind));
    let supported = match reached.kind {
        CheckedNodeKind::ScalarType(_) | CheckedNodeKind::BoundedDomain(_) => {
            scalar_type(reached.kind)
        }
        CheckedNodeKind::Value(ValueForm::Literal | ValueForm::Parameter)
        | CheckedNodeKind::Function(FunctionForm::PureFunction | FunctionForm::Predicate)
        | CheckedNodeKind::Expression(ExpressionForm::Reference) => scalar,
        CheckedNodeKind::Expression(ExpressionForm::Call) => {
            scalar && operation == Some("filament.op.function.call")
        }
        CheckedNodeKind::Expression(ExpressionForm::Binary) => {
            scalar
                && matches!(
                    operation,
                    Some(
                        "filament.op.integer.lt"
                            | "filament.op.integer.le"
                            | "filament.op.integer.gt"
                            | "filament.op.integer.ge"
                            | "filament.op.integer.eq"
                            | "filament.op.integer.ne"
                            | "filament.op.boolean.eq"
                            | "filament.op.boolean.ne"
                            | "filament.op.boolean.and"
                            | "filament.op.boolean.or"
                            | "filament.op.boolean.implies"
                    )
                )
        }
        CheckedNodeKind::Expression(ExpressionForm::Unary) => {
            scalar && operation == Some("filament.op.boolean.not")
        }
        CheckedNodeKind::Expression(ExpressionForm::Conversion) => {
            semantic_type.is_some_and(|node| integer_type(node.kind))
                && matches!(
                    operation,
                    Some("filament.op.numeric.convert" | "filament.op.numeric.narrow")
                )
                && matches!(term, CheckedTerm::Application { arguments, .. }
                    if arguments.first().and_then(|arg| argument_type(arg, members)).is_some_and(integer_type))
        }
        _ => false,
    };
    QualifiedNode {
        reached,
        occurrences,
        tuple,
        supported,
        callee: call_target(term),
    }
}

#[derive(Clone, Debug)]
enum CallTarget {
    Local(CheckedNodeId),
    Dependency {
        package: String,
        node: CheckedNodeId,
    },
}

fn call_target(term: &CheckedTerm) -> Option<CallTarget> {
    let CheckedTerm::Application {
        operation,
        arguments,
        ..
    } = term
    else {
        return None;
    };
    if operation.identity()? != "filament.op.function.call" {
        return None;
    }
    match arguments.first()? {
        CheckedTerm::Reference { target } => Some(CallTarget::Local(target.clone())),
        CheckedTerm::DependencyReference { package, node } => Some(CallTarget::Dependency {
            package: package.to_string(),
            node: node.clone(),
        }),
        _ => None,
    }
}

struct LocalWalk<'a> {
    nodes: Vec<QualifiedNode<'a>>,
    callees: Vec<CallTarget>,
}

fn local_walk<'a>(
    packages: &PackageClosure<'_>,
    index: usize,
    closure: &'a ContractReachedClosureV1<'a>,
    root: &CheckedNodeId,
    meter: &mut PrepareMeter<'_>,
) -> Result<LocalWalk<'a>, PreparationError> {
    let members: BTreeMap<_, _> = closure
        .nodes
        .iter()
        .map(|node| (&node.node.node_id, node))
        .collect();
    let package = packages.lowered[index].ok_or(PreparationError::PackageCorrespondence)?;
    let mut visited = BTreeSet::new();
    let mut pending = vec![root.clone()];
    let mut nodes = Vec::new();
    while let Some(key) = pending.pop() {
        meter.charge_block(0)?;
        if !visited.insert(key.clone()) {
            continue;
        }
        let node = members
            .get(&key)
            .copied()
            .ok_or_else(|| PreparationError::InconsistentClosure(key.clone()))?;
        if &key != root && matches!(node.kind, CheckedNodeKind::Function(_)) {
            continue;
        }
        pending.extend(node.node.dependencies.iter().cloned());
        if node.node.semantic_type != key {
            pending.push(node.node.semantic_type.clone());
        }
        let occurrences = packages.occurrences(index, node)?;
        let term = package
            .term(&node.node.node_id)
            .ok_or_else(|| PreparationError::InconsistentClosure(key.clone()))?;
        pending.extend(term.reference_targets().into_iter().cloned());
        nodes.push(qualify(node, term, &members, occurrences));
    }
    // Reference call discovery is source order, not graph/table/traversal order.
    nodes.sort_by(|left, right| {
        source_order(&left.occurrences)
            .cmp(&source_order(&right.occurrences))
            .then_with(|| {
                left.reached
                    .structural_key
                    .cmp(&right.reached.structural_key)
            })
    });
    let callees = nodes
        .iter()
        .filter_map(|node| node.callee.clone())
        .collect();
    Ok(LocalWalk { nodes, callees })
}

fn source_order(occurrences: &[SourceOccurrence]) -> Option<usize> {
    occurrences.iter().map(|item| item.source_map_index).min()
}

struct CollectedNode {
    closure_index: usize,
    key: CheckedNodeId,
    kind: CheckedNodeKind,
    occurrences: Vec<SourceOccurrence>,
    tuple: CapabilityTuple,
}

enum PendingRoot {
    Local { closure: usize, root: CheckedNodeId },
    Dependency { index: usize, root: CheckedNodeId },
}

fn prepare_one(
    request: &PreparationRequest<'_>,
    packages: &PackageClosure<'_>,
    key: &CheckedNodeId,
    meter: &mut PrepareMeter<'_>,
) -> Result<EntryOutcome, PreparationError> {
    let initial = match packages.reached(0, key)? {
        ContractRootViewV1::Lowered(closure) => closure,
        ContractRootViewV1::NonLowered(record) => {
            return Ok(EntryOutcome::LoweringRefused(Box::new(record.clone())))
        }
        ContractRootViewV1::Absent => {
            return Err(PreparationError::MissingLoweredEntry(key.clone()))
        }
    };
    let entry = initial.root_structural_key.structural_key().clone();
    let initial_root = initial.root.node_id.clone();
    let mut closures = vec![(0, initial)];
    let mut pending = VecDeque::from([PendingRoot::Local {
        closure: 0,
        root: initial_root,
    }]);
    let mut visited = BTreeSet::new();
    let mut visited_dependencies = BTreeSet::new();
    let mut emitted = BTreeSet::new();
    let mut qualified = Vec::new();
    while let Some(next) = pending.pop_front() {
        let (closure_index, root) = match next {
            PendingRoot::Local { closure, root } => (closure, root),
            PendingRoot::Dependency { index, root } => {
                if !visited_dependencies.insert((index, root.clone())) {
                    continue;
                }
                match packages.reached(index, &root)? {
                    ContractRootViewV1::Lowered(closure) => {
                        let root = closure.root.node_id.clone();
                        let next = closures.len();
                        closures.push((index, closure));
                        (next, root)
                    }
                    ContractRootViewV1::NonLowered(record) => {
                        return Ok(EntryOutcome::LoweringRefused(Box::new(record.clone())))
                    }
                    ContractRootViewV1::Absent => {
                        return Err(PreparationError::MissingLoweredEntry(root))
                    }
                }
            }
        };
        let (index, closure) = &closures[closure_index];
        let index = *index;
        if !visited.insert((index, root.clone())) {
            continue;
        }
        let local = local_walk(packages, index, closure, &root, meter)?;
        for node in local.nodes {
            if !node.supported {
                let occurrence = node
                    .occurrences
                    .iter()
                    .min_by_key(|item| item.source_map_index)
                    .cloned()
                    .ok_or_else(|| {
                        PreparationError::OccurrenceCorrespondence(
                            node.reached.structural_key.clone(),
                        )
                    })?;
                return Ok(EntryOutcome::Unsupported(UnsupportedConstruct {
                    tuple: node.tuple,
                    occurrence,
                }));
            }
            if emitted.insert((index, node.reached.structural_key.clone())) {
                qualified.push(CollectedNode {
                    closure_index,
                    key: node.reached.node.node_id.clone(),
                    kind: node.reached.kind,
                    occurrences: node.occurrences,
                    tuple: node.tuple,
                });
            }
        }
        for callee in local.callees {
            match callee {
                CallTarget::Local(node) => pending.push_back(PendingRoot::Local {
                    closure: closure_index,
                    root: node,
                }),
                CallTarget::Dependency { package, node } => {
                    let target_index = *packages
                        .dependency_indices
                        .get(&(index, package))
                        .ok_or(PreparationError::PackageCorrespondence)?;
                    pending.push_back(PendingRoot::Dependency {
                        index: target_index,
                        root: node,
                    });
                }
            }
        }
    }
    // Translation is paid only after all transitive constructs qualify.
    let mut tuples = BTreeSet::new();
    let mut translated = Vec::new();
    let mut sites = Vec::new();
    for qualified in qualified {
        meter.charge_node()?;
        let (package_index, closure) = &closures[qualified.closure_index];
        let reached = closure
            .nodes
            .iter()
            .find(|node| node.node.node_id == qualified.key)
            .ok_or_else(|| PreparationError::InconsistentClosure(qualified.key.clone()))?;
        let kind = qualified.kind;
        tuples.insert(qualified.tuple);
        for occurrence in &qualified.occurrences {
            if occurrence.occurrence.role != CheckedOccurrenceRole::Expression {
                continue;
            }
            if matches!(kind, CheckedNodeKind::Expression(ExpressionForm::Call)) {
                sites.push(Checkpoint {
                    family: StaticCheckpointFamily::FunctionCall,
                    occurrence: occurrence.clone(),
                });
            }
            if matches!(
                kind,
                CheckedNodeKind::Expression(_) | CheckedNodeKind::Value(_)
            ) {
                sites.push(Checkpoint {
                    family: StaticCheckpointFamily::Span,
                    occurrence: occurrence.clone(),
                });
            }
        }
        translated.push(TranslationNode {
            package_index: *package_index,
            node: reached.node.clone(),
            structural_key: reached.structural_key.clone(),
            source_occurrences: qualified.occurrences,
        });
    }
    let binding = ArtifactBinding {
        closure: packages.identity.clone(),
        declaration: CapabilityDeclaration {
            package: packages.identity[0].clone(),
            entry,
            accounting_identity: ACCOUNTING_IDENTITY.to_owned(),
            tuples: tuples.into_iter().collect(),
        },
        abi: request.abi.clone(),
        producer: request.producer.clone(),
    };
    let metadata = TranslationMetadata {
        format: METADATA_FORMAT.to_owned(),
        binding: binding.clone(),
        nodes: translated,
    };
    let checkpoints = CheckpointMap {
        format: CHECKPOINT_FORMAT.to_owned(),
        binding,
        sites,
    };
    let artifact = artifact_json(&metadata).map_err(PreparationError::Encoding)?;
    let map_artifact = artifact_json(&checkpoints).map_err(PreparationError::Encoding)?;
    let artifact = Artifact::new("aot-translation.json", artifact);
    let map_artifact = Artifact::new("aot-checkpoints.json", map_artifact);
    meter.charge_block(u64::try_from(artifact.contents.len()).unwrap_or(u64::MAX))?;
    meter.charge_block(u64::try_from(map_artifact.contents.len()).unwrap_or(u64::MAX))?;
    Ok(EntryOutcome::Supported(Box::new(PreparedEntry {
        metadata,
        checkpoints,
        artifact,
        map_artifact,
    })))
}

/// Qualify each selected lowered entry and generate its deterministic static
/// metadata. Any preparation limit or cancellation stops the complete request;
/// unsupported entries retain their per-entry disposition without artifacts.
#[implements("FR-060-AC-1", "FR-060-AC-2", "FR-060-AC-4", "FR-060-AC-5")]
pub fn prepare_translation_metadata(
    request: &PreparationRequest<'_>,
    meter: &mut PrepareMeter<'_>,
) -> Result<Vec<EntryOutcome>, PreparationError> {
    meter.charge_block(0)?;
    let packages = PackageClosure::new(request, meter)?;
    request
        .entries
        .iter()
        .map(|key| prepare_one(request, &packages, key, meter))
        .collect()
}
