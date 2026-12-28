// SPDX-License-Identifier: AGPL-3.0-or-later
#![forbid(unsafe_code)]

//! Exact, source-associated Verus emission for the first FR-059 operation postcondition.

use std::{
    ops::Range,
    path::{Path, PathBuf},
    sync::Arc,
};

use filament_checked::{key::DeclarationKey, model::state_clause::CheckedStateClause};
use filament_codegen_core::core::artifact::Artifact;
use filament_contract_model::CheckedUseLocationSlot;
use filament_exact::{Bounds, Stop, StorageBudget};
use filament_semantic_value::{provenance::OccurrenceKey, temporal::StateClauseKind};
use fsl_foundation::source::provenance::SourceRegion;
use fsl_package::{export_bindings, BoundItem, CheckedPackage};
use fsl_semantics::check::{
    AbstractionKey, CheckedBinding, CheckedFrameBinding, ObjectBinding, RustReceiver,
    SourceCheckedGraph, SourceUseBudget, SourceUseLocus, SourceUseRefusal,
};
use ix_trace_rs::implements;

mod lower;
mod refusal;
mod target;

pub use lower::{IntegerParameter, IntegerRepresentation, ReceiverInhabitant};
pub use refusal::{
    UnsupportedPostcondition, UnsupportedPrecondition, VerusGenerationError,
    VerusGenerationRefusal, VerusItemRefusal,
};

/// A local emission selection for one checked occurrence.
#[derive(Clone, Copy)]
pub enum VerusEmissionKind<'a> {
    /// Select the postcondition and its full owner-exported binding projection.
    Postcondition { bindings: &'a BoundItem },
    /// Select an invariant and independently name the method's owner export.
    RustLoopInvariant {
        method_occurrence: &'a OccurrenceKey,
    },
}

/// One explicitly selected checked operation precondition and its complete owner export.
#[derive(Clone, Copy)]
pub struct VerusPreconditionSelection<'a> {
    /// The exact checked precondition occurrence in the request's package.
    pub occurrence: &'a OccurrenceKey,
    /// The complete owner export for that occurrence.
    pub bindings: &'a BoundItem,
}

/// Inputs from the original checked owner and explicitly selected library root.
#[derive(Clone, Copy)]
pub struct VerusGenerationRequest<'a> {
    pub package: &'a CheckedPackage,
    pub occurrence: &'a OccurrenceKey,
    pub emission: VerusEmissionKind<'a>,
    /// The optional explicitly selected authored operation precondition.
    pub requires: Option<VerusPreconditionSelection<'a>>,
    pub library_root: &'a Path,
}

/// A generation result tied to the original checked owner and Rust definition.
pub struct VerusArtifact {
    owner: Arc<SourceCheckedGraph>,
    occurrence: OccurrenceKey,
    requires_occurrence: Option<OccurrenceKey>,
    function: Vec<String>,
    library_root: PathBuf,
    source_sha256: [u8; 32],
    source_body: Range<usize>,
    generated_body: Range<usize>,
    representation: IntegerRepresentation,
    inhabitant: ReceiverInhabitant,
    parameter: Option<IntegerParameter>,
    parameter_witness: Option<i64>,
    rust: Artifact,
    _retained_artifact: Option<filament_exact::StorageLease>,
}

impl std::fmt::Debug for VerusArtifact {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("VerusArtifact")
            .field("occurrence", &self.occurrence)
            .field("function", &self.function)
            .field("library_root", &self.library_root)
            .field("source_body", &self.source_body)
            .finish_non_exhaustive()
    }
}

impl VerusArtifact {
    /// Check the original in-process owner before using the claim association.
    #[implements("FR-059-AC-1")]
    pub fn owns_package(&self, package: &CheckedPackage) -> bool {
        std::ptr::eq(self.owner.as_ref(), package.checker_record())
    }

    pub fn occurrence(&self) -> &OccurrenceKey {
        &self.occurrence
    }
    /// The explicitly selected authored precondition occurrence, if any.
    #[implements("FR-059-AC-7")]
    pub fn requires_occurrence(&self) -> Option<&OccurrenceKey> {
        self.requires_occurrence.as_ref()
    }
    pub fn function(&self) -> &[String] {
        &self.function
    }
    pub fn library_root(&self) -> &Path {
        &self.library_root
    }
    pub fn source_sha256(&self) -> &[u8; 32] {
        &self.source_sha256
    }
    pub fn source_body(&self) -> Range<usize> {
        self.source_body.clone()
    }
    pub fn generated_body(&self) -> Range<usize> {
        self.generated_body.clone()
    }
    pub fn representation(&self) -> &IntegerRepresentation {
        &self.representation
    }
    /// Checked model parameter and its exported Rust argument, when present.
    pub fn parameter(&self) -> Option<&IntegerParameter> {
        self.parameter.as_ref()
    }
    /// Concrete parameter value in the complete generated entry witness.
    pub fn parameter_witness(&self) -> Option<i64> {
        self.parameter_witness
    }
    pub fn inhabitant(&self) -> &ReceiverInhabitant {
        &self.inhabitant
    }
    pub fn rust(&self) -> &Artifact {
        &self.rust
    }
}

/// Generate the selected postcondition on the original Rust method.
///
/// The caller-owned bounds and storage budget govern checked source traversal and exports.
#[implements(
    "FR-059-AC-1",
    "FR-059-AC-2",
    "FR-059-AC-3",
    "FR-059-AC-4",
    "FR-059-AC-7",
    "FR-059-AC-8",
    "FSpec-FR-350-AC-7",
    "FSpec-FR-350-AC-8"
)]
pub fn generate_verus_operation_contract(
    request: VerusGenerationRequest<'_>,
    bounds: &Bounds,
    storage: &StorageBudget,
) -> Result<VerusArtifact, VerusGenerationError> {
    generate(request, bounds, storage, &lower::ExactRules)
}

/// Concrete entry values in receiver-field then operation-parameter order.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct VerusEntryWitness {
    /// The selected receiver field's entry value.
    pub receiver: i64,
    /// The selected integer argument, if the operation takes one.
    pub parameter: Option<i64>,
}

/// Unvalidated rendering. It carries no feasibility evidence and cannot be passed to
/// the legacy installed Verus runner.
#[derive(Debug)]
pub struct UnvalidatedVerusArtifact(VerusArtifact);

impl UnvalidatedVerusArtifact {
    /// The original library file retained for verification-time freshness.
    pub fn library_root(&self) -> &Path {
        self.0.library_root()
    }

    /// The generator's digest of the original library bytes.
    pub fn source_sha256(&self) -> &[u8; 32] {
        self.0.source_sha256()
    }

    /// The selected generated function path.
    pub fn function(&self) -> &[String] {
        self.0.function()
    }

    /// Whether this artifact retains the original checked owner.
    pub fn owns_package(&self, package: &CheckedPackage) -> bool {
        self.0.owns_package(package)
    }

    /// The selected postcondition occurrence.
    pub fn occurrence(&self) -> &OccurrenceKey {
        self.0.occurrence()
    }

    /// The original authored precondition, when one was selected.
    pub fn requires_occurrence(&self) -> Option<&OccurrenceKey> {
        self.0.requires_occurrence()
    }

    /// The receiver representation and its selected entry value.
    pub fn inhabitant(&self) -> &ReceiverInhabitant {
        self.0.inhabitant()
    }

    /// The selected parameter entry value.
    pub fn parameter_witness(&self) -> Option<i64> {
        self.0.parameter_witness()
    }

    /// The generated Rust source for inspection.
    pub fn rust(&self) -> &Artifact {
        self.0.rust()
    }
}

/// Render the selected artifact at an entry without authenticating feasibility. This checks
/// binding, arity and representation and reserves the retained source before rendering.
pub fn render_unvalidated_verus_at_entry(
    request: VerusGenerationRequest<'_>,
    witness: VerusEntryWitness,
    bounds: &Bounds,
    storage: &StorageBudget,
) -> Result<UnvalidatedVerusArtifact, VerusGenerationError> {
    generate_at_entry(request, bounds, storage, &lower::ExactRules, Some(witness))
        .map(UnvalidatedVerusArtifact)
}

fn generate(
    request: VerusGenerationRequest<'_>,
    bounds: &Bounds,
    storage: &StorageBudget,
    rules: &impl lower::Rules,
) -> Result<VerusArtifact, VerusGenerationError> {
    generate_at_entry(request, bounds, storage, rules, None)
}

fn generate_at_entry(
    request: VerusGenerationRequest<'_>,
    bounds: &Bounds,
    storage: &StorageBudget,
    rules: &impl lower::Rules,
    witness: Option<VerusEntryWitness>,
) -> Result<VerusArtifact, VerusGenerationError> {
    let clause = find_clause(request.package, request.occurrence)?;
    let owner = request.package.checker_record();
    let locus = owner
        .occurrence_region(clause.identity().clone(), clause.claim())
        .ok_or(VerusItemRefusal::MissingLocus)?;

    let (bindings, requires) = match request.emission {
        VerusEmissionKind::Postcondition { bindings } => (bindings, request.requires.as_ref()),
        VerusEmissionKind::RustLoopInvariant { method_occurrence } => {
            let refusal = refuse_loop(&request, clause, method_occurrence, locus, bounds, storage)?;
            return Err(refusal.into());
        }
    };
    if clause.kind() != StateClauseKind::Postcondition {
        return Err(VerusItemRefusal::Postcondition {
            reason: UnsupportedPostcondition::Clause,
            locus,
        }
        .into());
    }

    let fresh = original_bindings(request.package, request.occurrence, &locus, bounds, storage)?;
    if &fresh != bindings {
        return Err(VerusItemRefusal::BindingMismatch { locus }.into());
    }
    let (declaring, frame) = bound_frame(&fresh, &request, &locus)?;
    let Some((object_key, object)) = bound_object(&fresh, &locus)? else {
        let body = clause.body().root();
        let locus = owner.region(body.location()).unwrap_or(locus);
        return Err(VerusItemRefusal::Postcondition {
            reason: UnsupportedPostcondition::Term,
            locus,
        }
        .into());
    };
    if !owns_context(&request, clause, declaring)
        || object_key != declaring
        || !frame_matches_postcondition(&request, frame)
    {
        return Err(invalid_rust_binding(
            frame.binding().function.as_str(),
            request.library_root,
            &locus,
        )
        .into());
    }

    let mut budget = LocatedBudget(bounds);
    let mut uses = owner
        .use_locations(
            clause.identity(),
            clause.claim(),
            CheckedUseLocationSlot::StateCondition,
            &mut budget,
        )
        .map_err(|refusal| {
            source_use_failure(refusal, request.occurrence, "postcondition", &locus)
        })?;
    let mut first_query = None;
    while let Some(row) = uses.next_location(&mut budget).map_err(|refusal| {
        source_use_failure(refusal, request.occurrence, "postcondition", &locus)
    })? {
        if first_query.is_none()
            && owner
                .semantic_graph()
                .node(row.application.clone())
                .is_some_and(|node| node.semantic_form() == "query")
        {
            first_query = Some(row.location);
        }
    }
    let unit_operation = clause.operation().is_some_and(|operation| {
        operation.declaration().result().is_none() && !operation.declaration().clock_result()
    });
    let mut projection = if unit_operation {
        lower::Projection::new_unit(
            clause,
            owner,
            object,
            object_key,
            bounds,
            storage,
            frame.binding(),
            request.occurrence,
            &locus,
            rules,
        )?
    } else {
        lower::Projection::new(
            clause, owner, object, object_key, bounds, storage, &locus, rules,
        )?
    };
    let condition = projection.lower(clause.body().root())?;
    let field = projection.into_field()?;
    if first_query != Some(field.location) {
        return Err(VerusItemRefusal::MissingLocus.into());
    }

    let mut requires_clause = None;
    let mut requires_occurrence = None;
    if let Some(selection) = requires {
        let (precondition, pre_locus) = selected_precondition(request.package, clause, selection)?;
        let checked = precondition;
        let fresh = original_precondition_bindings(
            request.package,
            selection.occurrence,
            &pre_locus,
            bounds,
            storage,
        )?;
        if &fresh != selection.bindings {
            return Err(VerusItemRefusal::PreconditionBindingMismatch {
                occurrence: selection.occurrence.clone(),
                locus: pre_locus,
            }
            .into());
        }
        let (pre_declaring, pre_frame) =
            bound_precondition_frame(&fresh, selection.occurrence, &pre_locus)?;
        let Some((pre_object_key, pre_object)) =
            bound_precondition_object(&fresh, selection.occurrence, &pre_locus)?
        else {
            return Err(unsupported_precondition(
                selection.occurrence,
                UnsupportedPrecondition::Clause,
                pre_locus,
            )
            .into());
        };
        if pre_declaring != declaring
            || pre_object_key != object_key
            || pre_frame.binding().function != frame.binding().function
            || pre_frame.binding().parameters != frame.binding().parameters
            || precondition.operation() != clause.operation()
            || !owns_context(&request, precondition, pre_declaring)
            || pre_frame.frame_nodes().map(|nodes| nodes.anchor())
                != request
                    .package
                    .checker_record()
                    .item_operation_contract_references(selection.occurrence)
                    .and_then(Result::ok)
                    .and_then(|references| references.operation)
        {
            return Err(VerusItemRefusal::PreconditionBindingMismatch {
                occurrence: selection.occurrence.clone(),
                locus: pre_locus,
            }
            .into());
        }
        let pre_field = lower_precondition(
            owner,
            checked,
            pre_object,
            pre_object_key,
            selection.occurrence,
            &pre_locus,
            &mut budget,
            bounds,
            storage,
            pre_frame.binding(),
            rules,
        )?;
        if pre_field.field.model_field != field.representation.model_field
            || pre_field.field.rust_field != field.representation.rust_field
            || pre_field.field.lower != field.representation.lower
            || pre_field.field.upper != field.representation.upper
            || !same_parameter(pre_field.parameter.as_ref(), field.parameter.as_ref())
        {
            return Err(unsupported_precondition(
                selection.occurrence,
                UnsupportedPrecondition::Term,
                pre_field.field.locus,
            )
            .into());
        }
        if witness.is_none() && !pre_field.holds_for_zero {
            return Err(unsupported_precondition(
                selection.occurrence,
                UnsupportedPrecondition::ReceiverInhabitant,
                pre_field.field.locus,
            )
            .into());
        }
        requires_clause = Some(pre_field.condition);
        requires_occurrence = Some(selection.occurrence.clone());
    }

    let entry = witness.unwrap_or(VerusEntryWitness {
        receiver: 0,
        parameter: field.parameter.as_ref().map(|_| 0),
    });
    let annotated = target::annotate(
        request.library_root,
        &fresh,
        &field,
        &condition,
        requires_clause.as_deref(),
        &locus,
        bounds,
        storage,
        rules,
        entry,
        witness.is_some(),
    )?;
    Ok(VerusArtifact {
        owner: request.package.shared_graph(),
        occurrence: request.occurrence.clone(),
        requires_occurrence,
        function: annotated.function,
        library_root: request.library_root.to_owned(),
        source_sha256: annotated.source_sha256,
        source_body: annotated.source_body,
        generated_body: annotated.generated_body,
        representation: field.representation,
        inhabitant: annotated.inhabitant,
        parameter_witness: entry.parameter,
        parameter: field.parameter,
        rust: annotated.rust,
        _retained_artifact: annotated.retained_artifact,
    })
}

fn find_clause<'a>(
    package: &'a CheckedPackage,
    occurrence: &OccurrenceKey,
) -> Result<&'a CheckedStateClause, VerusItemRefusal> {
    package
        .checked()
        .state_clauses()
        .iter()
        .find(|clause| {
            clause.identity() == occurrence.node() && clause.claim() == occurrence.origin()
        })
        .ok_or_else(|| VerusItemRefusal::UnknownOccurrence {
            occurrence: occurrence.clone(),
        })
}

#[implements("FR-059-AC-2", "FSpec-FR-353-AC-3")]
fn original_bindings(
    package: &CheckedPackage,
    occurrence: &OccurrenceKey,
    locus: &SourceRegion,
    bounds: &Bounds,
    storage: &StorageBudget,
) -> Result<BoundItem, VerusGenerationError> {
    export_bindings(package, std::slice::from_ref(occurrence), bounds, storage)?
        .pop()
        .ok_or_else(|| VerusItemRefusal::UnknownOccurrence {
            occurrence: occurrence.clone(),
        })?
        .map_err(|refusal| VerusItemRefusal::Export {
            refusal,
            locus: locus.clone(),
        })
        .map_err(Into::into)
}

#[implements("FR-059-AC-7")]
fn selected_precondition<'a>(
    package: &'a CheckedPackage,
    postcondition: &CheckedStateClause,
    selection: &VerusPreconditionSelection<'_>,
) -> Result<(&'a CheckedStateClause, SourceRegion), VerusItemRefusal> {
    let occurrence = selection.occurrence;
    let Some(precondition) = package.checked().state_clauses().iter().find(|clause| {
        clause.identity() == occurrence.node() && clause.claim() == occurrence.origin()
    }) else {
        return Err(VerusItemRefusal::PreconditionUnknownOccurrence {
            occurrence: occurrence.clone(),
        });
    };
    let owner = package.checker_record();
    let Some(locus) =
        owner.occurrence_region(precondition.identity().clone(), precondition.claim())
    else {
        return Err(VerusItemRefusal::PreconditionMissingLocus {
            occurrence: occurrence.clone(),
        });
    };
    if precondition.kind() != StateClauseKind::Precondition {
        return Err(unsupported_precondition(
            occurrence,
            UnsupportedPrecondition::Clause,
            locus,
        ));
    }
    if precondition.context() != postcondition.context()
        || precondition.operation().is_none()
        || precondition.operation() != postcondition.operation()
    {
        return Err(VerusItemRefusal::PreconditionBindingMismatch {
            occurrence: occurrence.clone(),
            locus,
        });
    }
    Ok((precondition, locus))
}

#[implements("FR-059-AC-7")]
fn original_precondition_bindings(
    package: &CheckedPackage,
    occurrence: &OccurrenceKey,
    locus: &SourceRegion,
    bounds: &Bounds,
    storage: &StorageBudget,
) -> Result<BoundItem, VerusGenerationError> {
    export_bindings(package, std::slice::from_ref(occurrence), bounds, storage)?
        .pop()
        .ok_or_else(|| VerusItemRefusal::PreconditionUnknownOccurrence {
            occurrence: occurrence.clone(),
        })?
        .map_err(|refusal| VerusItemRefusal::PreconditionExport {
            occurrence: occurrence.clone(),
            refusal,
            locus: locus.clone(),
        })
        .map_err(Into::into)
}

#[implements("FR-059-AC-7")]
fn bound_precondition_frame<'a>(
    bound: &'a BoundItem,
    occurrence: &OccurrenceKey,
    locus: &SourceRegion,
) -> Result<(&'a DeclarationKey, &'a CheckedFrameBinding), VerusItemRefusal> {
    let mut found = bound
        .bindings
        .iter()
        .filter_map(|(key, value)| match (key, value) {
            (AbstractionKey::Frame(key), CheckedBinding::Frame(frame)) => {
                Some((&key.declaring, frame))
            }
            _ => None,
        });
    let selected = found
        .next()
        .filter(|(_, frame)| frame.binding().receiver == RustReceiver::SelfValue);
    if found.next().is_some() {
        return Err(VerusItemRefusal::PreconditionBindingMismatch {
            occurrence: occurrence.clone(),
            locus: locus.clone(),
        });
    }
    selected.ok_or_else(|| VerusItemRefusal::PreconditionBindingMismatch {
        occurrence: occurrence.clone(),
        locus: locus.clone(),
    })
}

#[implements("FR-059-AC-7")]
fn bound_precondition_object<'a>(
    bound: &'a BoundItem,
    occurrence: &OccurrenceKey,
    locus: &SourceRegion,
) -> Result<Option<(&'a DeclarationKey, &'a ObjectBinding)>, VerusItemRefusal> {
    let mut found = bound
        .bindings
        .iter()
        .filter_map(|(key, value)| match (key, value) {
            (AbstractionKey::Object(key), CheckedBinding::Object(object)) => Some((key, object)),
            _ => None,
        });
    let selected = found.next();
    if found.next().is_some() {
        return Err(VerusItemRefusal::PreconditionBindingMismatch {
            occurrence: occurrence.clone(),
            locus: locus.clone(),
        });
    }
    Ok(selected)
}

#[implements("FR-059-AC-7")]
fn lower_precondition(
    owner: &SourceCheckedGraph,
    clause: &CheckedStateClause,
    object: &ObjectBinding,
    object_key: &DeclarationKey,
    occurrence: &OccurrenceKey,
    locus: &SourceRegion,
    allowance: &mut LocatedBudget<'_>,
    bounds: &Bounds,
    storage: &StorageBudget,
    frame: &fsl_semantics::check::FrameBinding,
    rules: &impl lower::Rules,
) -> Result<lower::LoweredPrecondition, VerusGenerationError> {
    let mut uses = owner
        .use_locations(
            clause.identity(),
            clause.claim(),
            CheckedUseLocationSlot::StateCondition,
            allowance,
        )
        .map_err(|refusal| source_use_failure(refusal, occurrence, "precondition", locus))?;
    let mut first_query = None;
    while let Some(row) = uses
        .next_location(allowance)
        .map_err(|refusal| source_use_failure(refusal, occurrence, "precondition", locus))?
    {
        if first_query.is_none()
            && owner
                .semantic_graph()
                .node(row.application.clone())
                .is_some_and(|node| node.semantic_form() == "query")
        {
            first_query = Some(row.location);
        }
    }
    let projection = if clause.parameters().len() > 1 {
        lower::Projection::new_unit(
            clause, owner, object, object_key, bounds, storage, frame, occurrence, locus, rules,
        )?
    } else {
        lower::Projection::new_precondition(
            clause, owner, object, object_key, bounds, storage, occurrence, locus, rules,
        )?
    };
    let lowered = projection.lower_precondition(clause.body().root())?;
    if first_query != Some(&lowered.location) {
        return Err(VerusItemRefusal::Precondition {
            occurrence: occurrence.clone(),
            reason: UnsupportedPrecondition::Observation,
            locus: owner
                .region(&lowered.location)
                .unwrap_or_else(|| locus.clone()),
        }
        .into());
    }
    Ok(lowered)
}

fn same_parameter(
    left: Option<&lower::IntegerParameter>,
    right: Option<&lower::IntegerParameter>,
) -> bool {
    match (left, right) {
        (None, None) => true,
        (Some(left), Some(right)) => {
            left.model == right.model
                && left.name == right.name
                && left.rust_name == right.rust_name
                && left.lower == right.lower
                && left.upper == right.upper
        }
        _ => false,
    }
}

fn bound_frame<'a>(
    bound: &'a BoundItem,
    request: &VerusGenerationRequest<'_>,
    locus: &SourceRegion,
) -> Result<(&'a DeclarationKey, &'a CheckedFrameBinding), VerusItemRefusal> {
    let mut found = bound
        .bindings
        .iter()
        .filter_map(|(key, value)| match (key, value) {
            (AbstractionKey::Frame(key), CheckedBinding::Frame(frame)) => {
                Some((&key.declaring, frame))
            }
            _ => None,
        });
    let selected = found
        .next()
        .ok_or_else(|| VerusItemRefusal::BindingMismatch {
            locus: locus.clone(),
        })?;
    if found.next().is_some() || selected.1.binding().receiver != RustReceiver::SelfValue {
        return Err(invalid_rust_binding(
            selected.1.binding().function.as_str(),
            request.library_root,
            locus,
        ));
    }
    Ok(selected)
}

fn bound_object<'a>(
    bound: &'a BoundItem,
    locus: &SourceRegion,
) -> Result<Option<(&'a DeclarationKey, &'a ObjectBinding)>, VerusItemRefusal> {
    let mut found = bound
        .bindings
        .iter()
        .filter_map(|(key, value)| match (key, value) {
            (AbstractionKey::Object(key), CheckedBinding::Object(object)) => Some((key, object)),
            _ => None,
        });
    let selected = found.next();
    if found.next().is_some() {
        return Err(VerusItemRefusal::BindingMismatch {
            locus: locus.clone(),
        });
    }
    Ok(selected)
}

fn owns_context(
    request: &VerusGenerationRequest<'_>,
    clause: &CheckedStateClause,
    declaring: &DeclarationKey,
) -> bool {
    request.package.checked().object_types().get(declaring) == Some(clause.context())
}

fn frame_matches_postcondition(
    request: &VerusGenerationRequest<'_>,
    frame: &CheckedFrameBinding,
) -> bool {
    let anchor = request
        .package
        .checker_record()
        .item_operation_contract_references(request.occurrence)
        .and_then(Result::ok)
        .and_then(|references| references.operation);
    anchor.is_some() && frame.frame_nodes().map(|nodes| nodes.anchor()) == anchor
}

#[implements("FR-059-AC-4", "FSpec-FR-350-AC-8")]
fn refuse_loop(
    request: &VerusGenerationRequest<'_>,
    invariant: &CheckedStateClause,
    method_occurrence: &OccurrenceKey,
    locus: SourceRegion,
    bounds: &Bounds,
    storage: &StorageBudget,
) -> Result<VerusItemRefusal, VerusGenerationError> {
    if !invariant.is_invariant() {
        return Err(VerusItemRefusal::BindingMismatch { locus }.into());
    }
    let owner = request.package.checker_record();
    let method_locus = owner
        .occurrence_region(method_occurrence.node().clone(), method_occurrence.origin())
        .unwrap_or_else(|| locus.clone());
    let method = original_bindings(
        request.package,
        method_occurrence,
        &method_locus,
        bounds,
        storage,
    )?;
    let (declaring, frame) = bound_frame(&method, request, &method_locus)?;
    if !owns_context(request, invariant, declaring) || frame.frame_nodes().is_none() {
        return Err(invalid_rust_binding(
            frame.binding().function.as_str(),
            request.library_root,
            &method_locus,
        )
        .into());
    }
    Ok(VerusItemRefusal::RustLoopInvariant { locus })
}

fn invalid_rust_binding(binding: &str, target: &Path, locus: &SourceRegion) -> VerusItemRefusal {
    VerusItemRefusal::InvalidRustBinding {
        binding: binding.to_owned(),
        target: target.to_owned(),
        locus: locus.clone(),
    }
}

struct LocatedBudget<'a>(&'a Bounds);

impl SourceUseBudget for LocatedBudget<'_> {
    type Error = Stop;

    fn visit(&mut self, _amount: u128, _locus: SourceUseLocus) -> Result<(), Self::Error> {
        self.0.poll()
    }
}

#[implements("FR-059-AC-7")]
fn source_use_failure(
    refusal: SourceUseRefusal<Stop>,
    occurrence: &OccurrenceKey,
    form: &'static str,
    locus: &SourceRegion,
) -> VerusGenerationError {
    match refusal {
        SourceUseRefusal::Budget(stop) => VerusGenerationError::Stopped(stop),
        refusal => VerusGenerationRefusal::SourceUse {
            occurrence: occurrence.clone(),
            form,
            refusal: Box::new(refusal),
            locus: locus.clone(),
        }
        .into(),
    }
}

#[implements("FR-059-AC-7")]
fn unsupported_precondition(
    occurrence: &OccurrenceKey,
    reason: UnsupportedPrecondition,
    locus: SourceRegion,
) -> VerusItemRefusal {
    VerusItemRefusal::Precondition {
        occurrence: occurrence.clone(),
        reason,
        locus,
    }
}

#[cfg(test)]
mod tests;
