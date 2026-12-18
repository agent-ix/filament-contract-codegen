//! Independent comparison between FSL's typed proof inputs and Codegen's checked read.
//!
//! The `CodegenEntryRead` values are produced by walking the admitted checked terms. They must
//! never be copied from `ProofJob::entries`; keeping this boundary separate lets the caller
//! reject a projection that lost a position, member path, domain or read/draw fact.

use filament_contract_model::{
    ApplicationOperator, CheckedMemberType, CheckedMemberTypeView, CheckedNodeId, CheckedNodeOwner,
    CheckedOccurrence,
    CheckedPackageV2, CheckedTerm, CheckedTraversalBudgetError,
};
use fsl_package::{EntryValueDomain, EntryValueSlot, ProofJob};
use serde::Serialize;

use super::context::GenerationContext;
use crate::core::requirement::RequirementOccurrence;
use crate::kani::identity::{ObligationKind, V2ClauseClaimField, V2ClauseSelection};

/// One entry access independently selected from Codegen's checked rule walk.
///
/// `position` and `anchor` are present only for a parameter. `declaring_type` is present only
/// for a receiver field. `owner` and `occurrence` identify the admitted dependency document
/// that owns `declaration`; they are retained even when the root package references that node.
pub(super) struct CodegenEntryRead<'a> {
    /// The owner package found by Codegen's funded walk over the admitted closure.
    pub(super) owner: &'a CheckedPackageV2,
    pub(super) declaration: CheckedNodeId,
    pub(super) occurrence: CheckedOccurrence,
    pub(super) name: String,
    pub(super) position: Option<usize>,
    pub(super) anchor: Option<CheckedNodeId>,
    pub(super) declaring_type: Option<CheckedNodeId>,
    pub(super) members: Vec<String>,
    /// Primitive domain independently selected from Codegen's checked clause reader.
    pub(super) domain: CodegenEntryDomain,
    /// Whether the selected rule expression reads this entry.
    pub(super) expression_read: bool,
    /// Whether Codegen's harness draws this entry.
    pub(super) draw: bool,
}

/// Domain extracted from the checked rule walk rather than copied from FSL's job.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(super) enum CodegenEntryDomain {
    /// A Boolean declaration.
    Boolean,
    /// An integer declaration with the exact finite range selected by the reader.
    Integer { lower: i128, upper: i128 },
}

/// The first difference between FSL's checked entries and Codegen's independently read entries.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct EntryValueMismatch {
    /// The precise projection dimension that differs.
    pub difference: EntryValueDifference,
    /// FSL's typed slot/domain/read projection, rendered for durable diagnostics.
    pub fsl_projection: String,
    /// Codegen's independently read slot/domain/read projection, rendered for diagnostics.
    pub codegen_projection: String,
}

/// First difference between the two independently obtained projections.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub enum EntryValueDifference {
    /// FSL's declaration, occurrence, or owning dependency is unavailable.
    Declaration,
    /// A parameter is absent, duplicated, or appears at a different signature position.
    ParameterPosition,
    /// A receiver field is absent, duplicated, or owned by another declared type.
    FieldOwner,
    /// The selected member path differs.
    Members,
    /// The checked type or admitted numeric/cardinality bounds differ.
    Domain,
    /// The rule reads/draws a different set of entries.
    Read,
    /// The generated draw layout differs for a postcondition.
    Draw,
    /// A Codegen entry has no FSL counterpart, or an FSL entry has no Codegen counterpart.
    Population,
}

/// A failed comparison or a stop charged to the original generation request.
#[derive(Debug)]
pub(super) enum EntryValueCheckError {
    /// The typed projections differ.
    Difference(EntryValueMismatch),
    /// The caller's original cancellation or work budget stopped owner admission.
    Stopped(CheckedTraversalBudgetError),
}

/// Compare an independent Codegen read against the original FSL projection.
///
/// Every access is matched by checked owner, declaration, occurrence and parameter position (or
/// declaring type), then its member path, domain and read/draw status are compared. Duplicate
/// identical rows are retained as multiplicities: comparing sets here would let an omitted read
/// disappear behind an equal sibling.
pub(super) fn compare_entry_values(
    context: &mut GenerationContext<'_>,
    request_index: usize,
    job: &ProofJob<'_>,
    kind: EntryUseKind,
    codegen: &[CodegenEntryRead<'_>],
) -> Result<(), EntryValueCheckError> {
    let different = |difference, fsl_projection: String, codegen_projection: String| {
        EntryValueCheckError::Difference(EntryValueMismatch {
            difference,
            fsl_projection,
            codegen_projection,
        })
    };
    let entries = job.entries().values();
    let entry_count = entries.len();
    if entry_count != codegen.len() {
        return Err(different(
            EntryValueDifference::Population,
            format!("{entry_count} FSL entries"),
            format!("{} Codegen entries", codegen.len()),
        ));
    }

    context
        .index_entry(
            request_index,
            "allocate proof-entry comparison bitmap",
            filament_contract_model::CheckedTraversalFootprint {
                logical_units: codegen.len() as u128,
                owned_bytes: codegen.len() as u128 * std::mem::size_of::<bool>() as u128,
            },
        )
        .map_err(EntryValueCheckError::Stopped)?;
    let mut matched = vec![false; codegen.len()];
    for entry in entries {
        context
            .work(request_index, "compare FSL proof entry", 1)
            .map_err(EntryValueCheckError::Stopped)?;
        let (declaration, name, position, anchor, declaring_type) = match entry.slot() {
            EntryValueSlot::Parameter {
                position,
                anchor,
                declaration: node,
                name,
            } => (
                node,
                name,
                Some(*position),
                anchor.as_ref(),
                None,
            ),
            EntryValueSlot::Field { name, declaring_type, .. } => {
                (
                    declaring_type,
                    name,
                    None,
                    None,
                    Some(declaring_type),
                )
            }
        };

        let expected_owner = resolve_owner(
            context,
            request_index,
            job,
            declaration,
            &entry.occurrence(),
        )?;

        let mut candidate = None;
        for (index, use_) in codegen.iter().enumerate() {
            context
                .work(request_index, "compare typed proof-entry projection", 1)
                .map_err(EntryValueCheckError::Stopped)?;
            if !matched[index]
                && std::ptr::eq(use_.owner, expected_owner)
                && use_.owner.name() == declaration.package.as_ref()
                && &use_.declaration == declaration
                && use_.name == *name
                && &use_.occurrence == entry.occurrence()
                && use_.position == position
                && use_.anchor.as_ref() == anchor
                && use_.declaring_type.as_ref() == declaring_type
            {
                if candidate.replace(index).is_some() {
                    return Err(different(
                        EntryValueDifference::Declaration,
                        format!("ambiguous FSL {}; domain={:?}", fsl_summary(entry), entry.domain()),
                        format!("multiple Codegen owner/declaration matches at index {index}"),
                    ));
                }
            }
        }
        let Some(index) = candidate else {
            return Err(different(
                match entry.slot() {
                    EntryValueSlot::Parameter { .. } => EntryValueDifference::ParameterPosition,
                    EntryValueSlot::Field { .. } => EntryValueDifference::FieldOwner,
                },
                format!("{}; domain={:?}; read={}", fsl_summary(entry), entry.domain(), entry.read()),
                format!("no Codegen entry matches this checked slot; total={}", codegen.len()),
            ));
        };
        matched[index] = true;
        let use_ = &codegen[index];
        if use_.members != entry.members() {
            return Err(different(
                EntryValueDifference::Members,
                format!("{}; members={:?}", fsl_summary(entry), entry.members()),
                codegen_summary(use_),
            ));
        }
        if !domain_matches(&use_.domain, entry.domain()) {
            return Err(different(
                EntryValueDifference::Domain,
                format!("{}; domain={:?}", fsl_summary(entry), entry.domain()),
                codegen_summary(use_),
            ));
        }
        match kind {
            EntryUseKind::Precondition | EntryUseKind::Invariant
                if use_.expression_read != entry.read() =>
            {
                return Err(different(
                    EntryValueDifference::Read,
                    format!("{}; read={}", fsl_summary(entry), entry.read()),
                    format!("{}; expression_read={}", codegen_summary(use_), use_.expression_read),
                ));
            }
            EntryUseKind::Postcondition if use_.draw != entry.read() => {
                return Err(different(
                    EntryValueDifference::Draw,
                    format!("{}; read={}", fsl_summary(entry), entry.read()),
                    format!("{}; draw={}", codegen_summary(use_), use_.draw),
                ));
            }
            _ => {}
        }
    }

    let mut unmatched = 0usize;
    for is_matched in &matched {
        context
            .work(request_index, "verify Codegen proof-entry population", 1)
            .map_err(EntryValueCheckError::Stopped)?;
        if !*is_matched {
            unmatched = unmatched.saturating_add(1);
        }
    }
    if unmatched == 0 {
        Ok(())
    } else {
        Err(different(
            EntryValueDifference::Population,
            format!("{entry_count} FSL entries"),
            format!("{unmatched} unmatched Codegen entries"),
        ))
    }
}

/// Independently compare FSL's per-operation invariant preservation groups with Codegen's
/// admitted operation census, declaration reader and operation-anchor graph.
pub(super) fn compare_preservation_entries(
    context: &mut GenerationContext<'_>,
    request_index: usize,
    job: &ProofJob<'_>,
    package: &CheckedPackageV2,
    context_node: &CheckedNodeId,
    operations: &filament_contract_model::CheckedModelOperations<'_>,
) -> Result<(), EntryValueCheckError> {
    let different = |difference, fsl_projection: String, codegen_projection: String| {
        EntryValueCheckError::Difference(EntryValueMismatch {
            difference,
            fsl_projection,
            codegen_projection,
        })
    };
    let groups = job.entries().preservation();
    if groups.len() != operations.operations().len() {
        return Err(different(
            EntryValueDifference::Population,
            format!("{} preservation groups", groups.len()),
            format!("{} admitted operations", operations.operations().len()),
        ));
    }
    for (group_index, (group, operation)) in groups
        .iter()
        .zip(operations.operations())
        .enumerate()
    {
        context
            .work(request_index, "compare invariant preservation operation", 1)
            .map_err(EntryValueCheckError::Stopped)?;
        if group.identity() != operation.identity()
            || group.binding.operation.as_ref() != operation.name()
            || group.binding.context != *context_node
            || group.receiver.type_id != *context_node
            || group.declaring.type_id != *operation.declaring_node_id()
        {
            return Err(different(
                EntryValueDifference::FieldOwner,
                format!("FSL preservation group {} ({})", group_index, group.identity()),
                format!(
                    "Codegen operation {} ({}) in context {:?}",
                    operation.name(),
                    operation.identity(),
                    operation.context()
                ),
            ));
        }

        let mut matching_anchor = None;
        for owner in std::iter::once(job.package()).chain(job.dependencies()) {
            context
                .work(request_index, "scan admitted operation-anchor owner", 1)
                .map_err(EntryValueCheckError::Stopped)?;
            for node in &owner.resolved_graph().nodes {
                context
                    .work(request_index, "scan admitted operation anchor", 1)
                    .map_err(EntryValueCheckError::Stopped)?;
                let Some(CheckedTerm::OperationAnchorBody(body)) = owner.term(&node.node_id) else {
                    continue;
                };
                let Some([anchor_context, anchor_operation, anchor_frame]) =
                    crate::core::ir::checked_term::bound_members(
                        &body.members,
                        ["context", "operation", "frame"],
                    )
                else {
                    continue;
                };
                let (Some(anchor_context), Some(anchor_frame), Some(anchor_operation)) = (
                    crate::core::ir::checked_term::reference(anchor_context),
                    crate::core::ir::checked_term::reference(anchor_frame),
                    crate::core::ir::checked_term::literal(
                        anchor_operation,
                        filament_contract_model::LiteralKind::Text,
                    ),
                ) else {
                    continue;
                };
        if anchor_context == context_node
                    && anchor_operation == operation.name()
                    && anchor_frame == &group.operation_node
                {
                    context
                        .index_entry(
                            request_index,
                            "retain checked invariant operation anchor",
                            filament_contract_model::CheckedTraversalFootprint {
                                logical_units: 1,
                                owned_bytes: std::mem::size_of::<CheckedNodeId>() as u128,
                            },
                        )
                        .map_err(EntryValueCheckError::Stopped)?;
                    if matching_anchor.replace((owner, node.node_id.clone())).is_some() {
                        return Err(different(
                            EntryValueDifference::Declaration,
                            format!("one anchor for {}", operation.name()),
                            "multiple matching checked operation anchors".to_owned(),
                        ));
                    }
                }
            }
        }
        let Some((anchor_owner, expected_anchor)) = matching_anchor else {
            return Err(different(
                EntryValueDifference::Declaration,
                format!("anchor={:?} operation_node={:?}", group.anchor, group.operation_node),
                format!("no checked anchor for operation {}", operation.name()),
            ));
        };
        if !std::ptr::eq(anchor_owner, package)
            || group.anchor != expected_anchor
            || group.operation_node.package.as_ref() != anchor_owner.name()
        {
            return Err(different(
                EntryValueDifference::Declaration,
                format!("anchor={:?} operation_node={:?}", group.anchor, group.operation_node),
                format!("checked anchor={expected_anchor:?} operation={}", operation.name()),
            ));
        }
        if group.parameters().len() != operation.parameters().len() {
            return Err(different(
                EntryValueDifference::Population,
                format!("{} parameter entries", group.parameters().len()),
                format!("{} declared parameters", operation.parameters().len()),
            ));
        }
        context
            .index_entry(
                request_index,
                "retain invariant operation parameter signature",
                filament_contract_model::CheckedTraversalFootprint {
                    logical_units: operation.parameters().len() as u128,
                    owned_bytes: (operation.parameters().len()
                        * std::mem::size_of::<&str>()) as u128,
                },
            )
            .map_err(EntryValueCheckError::Stopped)?;
        let parameter_names = operation
            .parameters()
            .iter()
            .map(|parameter| parameter.name())
            .collect::<Vec<_>>();
        let declarations = operation_parameter_declarations(
            context,
            request_index,
            job,
            &group.anchor,
            &parameter_names,
            group.parameters(),
        )?;
        for (position, (entry, parameter)) in group
            .parameters()
            .iter()
            .zip(operation.parameters())
            .enumerate()
        {
            context
                .work(request_index, "compare invariant operation parameter", 1)
                .map_err(EntryValueCheckError::Stopped)?;
            let EntryValueSlot::Parameter {
                position: actual_position,
                anchor,
                declaration,
                name,
            } = entry.slot()
            else {
                return Err(different(
                    EntryValueDifference::ParameterPosition,
                    format!("parameter position {position}"),
                    format!("non-parameter slot {}", fsl_summary(entry)),
                ));
            };
            if *actual_position != position
                || anchor.as_ref() != Some(&group.anchor)
                || name != parameter.name()
            {
                return Err(different(
                    EntryValueDifference::ParameterPosition,
                    format!("{}", fsl_summary(entry)),
                    format!("parameter {} at position {position}", parameter.name()),
                ));
            }
            let (owner, expected_declaration, expected_occurrence) = &declarations[position];
            if declaration != expected_declaration || entry.occurrence() != expected_occurrence {
                return Err(different(
                    EntryValueDifference::Declaration,
                    format!("{} occurrence={:?}", fsl_summary(entry), entry.occurrence()),
                    format!(
                        "owner={} declaration={:?} occurrence={:?}",
                        owner.name(), expected_declaration, expected_occurrence
                    ),
                ));
            }
            let domain = match parameter.member_type() {
                Some(CheckedMemberType::Boolean) => CodegenEntryDomain::Boolean,
                Some(CheckedMemberType::IntRange { lower, upper }) if lower <= upper => {
                    CodegenEntryDomain::Integer {
                        lower: *lower,
                        upper: *upper,
                    }
                }
                _ => {
                    return Err(different(
                        EntryValueDifference::Domain,
                        format!("{} domain={:?}", fsl_summary(entry), entry.domain()),
                        "operation parameter is not in the supported Boolean/integer domain".to_owned(),
                    ));
                }
            };
            if !domain_matches(&domain, entry.domain()) {
                return Err(different(
                    EntryValueDifference::Domain,
                    format!("{} domain={:?}", fsl_summary(entry), entry.domain()),
                    format!("operation parameter domain={domain:?}"),
                ));
            }
            if !entry.members().is_empty() {
                return Err(different(
                    EntryValueDifference::Members,
                    format!("{} members={:?}", fsl_summary(entry), entry.members()),
                    "Codegen operation census does not expose a member path for this parameter".to_owned(),
                ));
            }
            if !entry.read() {
                return Err(different(
                    EntryValueDifference::Draw,
                    format!("{} read=false", fsl_summary(entry)),
                    "the preservation harness draws every admitted operation parameter".to_owned(),
                ));
            }
        }
    }
    Ok(())
}

fn operation_parameter_declarations<'a>(
    context: &mut GenerationContext<'_>,
    request_index: usize,
    job: &'a ProofJob<'_>,
    anchor: &CheckedNodeId,
    expected_names: &[&str],
    expected_entries: &[fsl_package::EntryValue],
) -> Result<Vec<(&'a CheckedPackageV2, CheckedNodeId, CheckedOccurrence)>, EntryValueCheckError> {
    use crate::core::ir::checked_term::{application, reference};
    let mismatch = |codegen_projection: String| EntryValueCheckError::Difference(EntryValueMismatch {
        difference: EntryValueDifference::Declaration,
        fsl_projection: format!("checked parameter declarations at anchor={anchor:?}"),
        codegen_projection,
    });
    let mut selected: Option<Vec<CheckedNodeId>> = None;
    for owner in std::iter::once(job.package()).chain(job.dependencies()) {
        context
            .work(request_index, "scan operation clause owners for signature binders", 1)
            .map_err(EntryValueCheckError::Stopped)?;
        for node in &owner.resolved_graph().nodes {
            context
                .work(request_index, "scan operation clause signature binders", 1)
                .map_err(EntryValueCheckError::Stopped)?;
            let Some(arguments) = owner.term(&node.node_id).and_then(|term| {
                application(
                    term,
                    ApplicationOperator::StateClause,
                    "filament.op.state.clause",
                )
            }) else {
                continue;
            };
            let Some(kind) = owner
                .term(&node.node_id)
                .and_then(|term| match term {
                    CheckedTerm::Application { operation, .. } => {
                        operation
                            .state_clause_kind()
                            .ok()
                            .flatten()
                            .filter(|_| operation.execution_point().is_none())
                    }
                    _ => None,
                })
            else {
                continue;
            };
            if !matches!(kind, filament_contract_model::StateClauseKind::Precondition | filament_contract_model::StateClauseKind::Postcondition) {
                continue;
            }
            let Some([binders, clause_anchor, _]) = <&[CheckedTerm; 3]>::try_from(arguments).ok() else {
                continue;
            };
            if reference(clause_anchor) != Some(anchor) {
                continue;
            }
            let CheckedTerm::Aggregate { members, .. } = binders else {
                return Err(mismatch("matching operation clause has no checked binder aggregate".to_owned()));
            };
            let mut actual = Vec::new();
            let mut names = Vec::new();
            for member in members {
                context
                    .work(request_index, "read operation clause parameter binder", 1)
                    .map_err(EntryValueCheckError::Stopped)?;
                let id = reference(member)
                    .ok_or_else(|| mismatch("operation clause binder is not a checked reference".to_owned()))?;
                let declaration = owner
                    .parameter_declaration(id)
                    .map_err(|_| mismatch("operation clause binder has no checked parameter declaration".to_owned()))?;
                context
                    .index_entry(
                        request_index,
                        "retain operation clause parameter declaration",
                        filament_contract_model::CheckedTraversalFootprint {
                            logical_units: 1,
                            owned_bytes: std::mem::size_of::<CheckedNodeId>() as u128
                                + declaration.name.len() as u128,
                        },
                    )
                    .map_err(EntryValueCheckError::Stopped)?;
                actual.push(id.clone());
                names.push(declaration.name.to_string());
            }
            let start = usize::from(names.first().is_some_and(|name| name == "self"));
            let result_offset = usize::from(names.get(start).is_some_and(|name| name == "result"));
            let parameter_count = names.len().saturating_sub(start + result_offset);
            if parameter_count != expected_names.len() {
                continue;
            }
            let mut names_match = true;
            for (actual_name, expected_name) in names
                .iter()
                .skip(start + result_offset)
                .zip(expected_names)
            {
                context
                    .work(request_index, "compare operation clause signature binders", 1)
                    .map_err(EntryValueCheckError::Stopped)?;
                if actual_name != expected_name {
                    names_match = false;
                    break;
                }
            }
            if !names_match {
                continue;
            }
            context
                .index_entry(
                    request_index,
                    "retain operation parameter declaration identities",
                    filament_contract_model::CheckedTraversalFootprint {
                        logical_units: parameter_count as u128,
                        owned_bytes: parameter_count as u128
                            * std::mem::size_of::<CheckedNodeId>() as u128,
                    },
                )
                .map_err(EntryValueCheckError::Stopped)?;
            let mut ids = Vec::with_capacity(parameter_count);
            for id in actual.iter().skip(start + result_offset) {
                context
                    .work(request_index, "retain operation parameter identity", 1)
                    .map_err(EntryValueCheckError::Stopped)?;
                ids.push(id.clone());
            }
            if selected
                .as_ref()
                .is_some_and(|previous| previous.as_slice() != ids.as_slice())
            {
                return Err(mismatch("operation clauses disagree on parameter declaration identities".to_owned()));
            }
            selected = Some(ids);
        }
    }
    let ids = selected.ok_or_else(|| mismatch("no matching operation clause supplies an independent checked parameter identity".to_owned()))?;
    if ids.len() != expected_names.len() {
        return Err(mismatch("operation clause signature length differs from the operation census".to_owned()));
    }
    if expected_entries.len() != ids.len() {
        return Err(mismatch("FSL invariant parameter occurrence count differs from the checked signature".to_owned()));
    }
    let mut declarations = Vec::new();
    for (id, entry) in ids.into_iter().zip(expected_entries) {
        let (owner, occurrence) = resolve_declaration_occurrence(
            context,
            request_index,
            job,
            &id,
            Some(entry.occurrence()),
        )?;
        context
            .index_entry(
                request_index,
                "retain owner-checked invariant parameter declaration",
                filament_contract_model::CheckedTraversalFootprint {
                    logical_units: 1,
                    owned_bytes: std::mem::size_of::<CheckedNodeId>() as u128
                        + std::mem::size_of::<CheckedOccurrence>() as u128,
                },
            )
            .map_err(EntryValueCheckError::Stopped)?;
        declarations.push((owner, id, occurrence));
    }
    Ok(declarations)
}

/// Preserve the legacy local `V2ClauseSelection` check without constructing a second FSL
/// parameter/read record. Exact positions, owner identities, member paths and read/draw semantics
/// are checked by [`compare_entry_values`]; this final comparison checks the lowerer's local
/// rendering projection against the same borrowed producer values.
pub(super) fn compare_local_selection(
    context: &mut GenerationContext<'_>,
    request_index: usize,
    entries: &fsl_package::EntryValues,
    kind: ObligationKind,
    selection: &V2ClauseSelection,
) -> Result<Option<V2ClauseClaimField>, EntryValueCheckError> {
    let is_precondition = kind == ObligationKind::Precondition;
    context
        .index_entry(
            request_index,
            "allocate local clause-selection comparison maps",
            filament_contract_model::CheckedTraversalFootprint {
                logical_units: (selection.parameters.len() + selection.state_reads.len()) as u128,
                owned_bytes: (selection.parameters.len() + selection.state_reads.len()) as u128
                    * std::mem::size_of::<bool>() as u128,
            },
        )
        .map_err(EntryValueCheckError::Stopped)?;
    let mut parameter_used = vec![false; selection.parameters.len()];
    let mut read_used = vec![false; selection.state_reads.len()];
    for entry in entries.values() {
        context
            .work(request_index, "compare local clause selection", 1)
            .map_err(EntryValueCheckError::Stopped)?;
        if is_precondition && !entry.read() {
            continue;
        }
        if !entry.members().is_empty() {
            return Ok(Some(match entry.slot() {
                EntryValueSlot::Parameter { .. } => V2ClauseClaimField::Parameters,
                EntryValueSlot::Field { .. } => V2ClauseClaimField::StateReads,
            }));
        }
        let bounds = match entry.domain() {
            EntryValueDomain::Boolean => Some((0_i64, 1_i64)),
            EntryValueDomain::Integer { bounds: Some(bounds) } => match (
                bounds.lower().to_string().parse::<i64>().ok(),
                bounds.upper().to_string().parse::<i64>().ok(),
            ) {
                (Some(lower), Some(upper)) => Some((lower, upper)),
                _ => None,
            },
            _ => None,
        };
        match entry.slot() {
            EntryValueSlot::Parameter { name, .. } => {
                let Some((minimum, maximum)) = bounds else {
                    return Ok(Some(V2ClauseClaimField::Parameters));
                };
                let mut found = None;
                for (index, parameter) in selection.parameters.iter().enumerate() {
                    context
                        .work(request_index, "match local parameter selection", 1)
                        .map_err(EntryValueCheckError::Stopped)?;
                    if !parameter_used[index]
                        && parameter.name == *name
                        && parameter.minimum == minimum
                        && parameter.maximum == maximum
                    {
                        if found.replace(index).is_some() {
                            return Ok(Some(V2ClauseClaimField::Parameters));
                        }
                    }
                }
                let Some(index) = found else {
                    return Ok(Some(V2ClauseClaimField::Parameters));
                };
                parameter_used[index] = true;
            }
            EntryValueSlot::Field { name, declaring_type } => {
                let Some((minimum, maximum)) = bounds else {
                    return Ok(Some(V2ClauseClaimField::StateReads));
                };
                let mut found = None;
                for (index, read) in selection.state_reads.iter().enumerate() {
                    context
                        .work(request_index, "match local state-read selection", 1)
                        .map_err(EntryValueCheckError::Stopped)?;
                    if !read_used[index]
                        && read.field_name == *name
                        && read.declaring_node_id == *declaring_type
                        && read.minimum == minimum
                        && read.maximum == maximum
                        && read.element.is_none()
                    {
                        if found.replace(index).is_some() {
                            return Ok(Some(V2ClauseClaimField::StateReads));
                        }
                    }
                }
                let Some(index) = found else {
                    return Ok(Some(V2ClauseClaimField::StateReads));
                };
                read_used[index] = true;
            }
        }
    }
    context
        .work(
            request_index,
            "verify local clause-selection population",
            (parameter_used.len() + read_used.len()) as u128,
        )
        .map_err(EntryValueCheckError::Stopped)?;
    if parameter_used.iter().any(|used| !used) {
        return Ok(Some(V2ClauseClaimField::Parameters));
    }
    if read_used.iter().any(|used| !used) {
        return Ok(Some(V2ClauseClaimField::StateReads));
    }
    Ok(None)
}

/// Read the selected clause's inputs independently from its checked terms and the admitted
/// clause reader. The binder IDs come from the state-clause aggregate, not from FSL's slots.
pub(super) fn read_codegen_entries<'a>(
    context: &mut GenerationContext<'_>,
    request_index: usize,
    job: &'a ProofJob<'_>,
    package: &'a CheckedPackageV2,
    occurrence: &RequirementOccurrence,
    kind: EntryUseKind,
) -> Result<Vec<CodegenEntryRead<'a>>, EntryValueCheckError> {
    use crate::core::ir::{checked_term::{application, reference}, clause::{read_clause, ClauseInputSide, ClauseLeaf, ClauseGraphView}};

    let mismatch = |difference, detail: &str| EntryValueCheckError::Difference(EntryValueMismatch {
        difference,
        fsl_projection: format!("claim={:?}", job.claim().node()),
        codegen_projection: detail.to_owned(),
    });
    let root = &occurrence.node_id;
    let [binders, anchor, _] = application(
        package.term(root).ok_or_else(|| mismatch(EntryValueDifference::Declaration, "selected state clause has no term"))?,
        ApplicationOperator::StateClause,
        "filament.op.state.clause",
    )
    .ok_or_else(|| mismatch(EntryValueDifference::Declaration, "selected rule is not a checked state clause"))?
    else {
        return Err(mismatch(EntryValueDifference::Declaration, "state clause has an unexpected arity"));
    };
    let anchor = reference(anchor)
        .ok_or_else(|| mismatch(EntryValueDifference::Declaration, "state clause anchor is not a checked reference"))?
        .clone();
    let CheckedTerm::Aggregate { members, .. } = binders else {
        return Err(mismatch(EntryValueDifference::Declaration, "state clause binders are not a checked aggregate"));
    };
    let mut parameter_binders = Vec::new();
    for member in members {
        context
            .work(request_index, "read checked clause binder", 1)
            .map_err(EntryValueCheckError::Stopped)?;
        let declaration = reference(member)
            .ok_or_else(|| mismatch(EntryValueDifference::Declaration, "state clause binder is not a checked reference"))?;
        let parameter = package
            .parameter_declaration(declaration)
            .map_err(|_| mismatch(EntryValueDifference::Declaration, "state clause binder has no checked declaration"))?;
        context
            .index_entry(
                request_index,
                "retain checked clause binder",
                filament_contract_model::CheckedTraversalFootprint {
                    logical_units: 1,
                    owned_bytes: std::mem::size_of::<(String, CheckedNodeId)>() as u128
                        + parameter.name.len() as u128,
                },
            )
            .map_err(EntryValueCheckError::Stopped)?;
        parameter_binders.push((parameter.name.to_string(), declaration.clone()));
    }
    let start = usize::from(parameter_binders.first().is_some_and(|(name, _)| name == "self"));
    let result_offset = usize::from(
        parameter_binders
            .get(start)
            .is_some_and(|(name, _)| name == "result"),
    );
    let operation_parameter_count = parameter_binders
        .len()
        .saturating_sub(start + result_offset);
    context
        .index_entry(
            request_index,
            "retain checked operation parameter index",
            filament_contract_model::CheckedTraversalFootprint {
                logical_units: operation_parameter_count as u128,
                owned_bytes: (operation_parameter_count
                    * std::mem::size_of::<(&str, usize, &CheckedNodeId)>()) as u128,
            },
        )
        .map_err(EntryValueCheckError::Stopped)?;
    let operation_parameters = parameter_binders
        .iter()
        .skip(start + result_offset)
        .enumerate()
        .map(|(position, (name, id))| (name.as_str(), position, id))
        .collect::<Vec<_>>();

    context
        .work(request_index, "read checked clause terms", 1)
        .map_err(EntryValueCheckError::Stopped)?;
    let view = ClauseGraphView::try_new(package, || {
        context
            .work(request_index, "index checked clause node", 1)
            .map_err(|stop| stop)
    })
    .map_err(EntryValueCheckError::Stopped)?;
    let condition = read_clause(root, &view)
        .ok_or_else(|| mismatch(EntryValueDifference::Read, "the checked clause reader refused the selected clause"))?;

    let input_facts = condition.inputs;
    let copied_input_bytes = input_facts
        .iter()
        .map(|input| {
            std::mem::size_of_val(input) as u128
                + input.name.len() as u128
                + match &input.leaf {
                    ClauseLeaf::Payload(path) => path.len() as u128,
                    ClauseLeaf::Whole | ClauseLeaf::Presence => 0,
                }
        })
        .sum::<u128>();
    context
        .index_entry(
            request_index,
            "retain checked clause input facts",
            filament_contract_model::CheckedTraversalFootprint {
                logical_units: input_facts.len() as u128,
                owned_bytes: copied_input_bytes,
            },
        )
        .map_err(EntryValueCheckError::Stopped)?;
    let mut output = Vec::new();
    let mut expression_parameters = std::collections::BTreeSet::new();
    let mut expression_fields = std::collections::BTreeSet::new();
    for input in &input_facts {
        context
            .work(request_index, "project checked clause input", 1)
            .map_err(EntryValueCheckError::Stopped)?;
        let (declaration, position, declaring_type) = match input.side {
            ClauseInputSide::Parameter => {
                let mut match_ = None;
                for candidate in &operation_parameters {
                    context
                        .work(request_index, "resolve checked parameter declaration", 1)
                        .map_err(EntryValueCheckError::Stopped)?;
                    if candidate.0 == input.name {
                        if match_.replace(*candidate).is_some() {
                            return Err(mismatch(EntryValueDifference::ParameterPosition, "clause parameter name is ambiguous in the checked signature"));
                        }
                    }
                }
                let Some((_, position, declaration)) = match_ else {
                    return Err(mismatch(EntryValueDifference::ParameterPosition, "clause parameter does not bind to the checked operation signature"));
                };
                if declaration.package.as_ref() != package.name() {
                    return Err(mismatch(EntryValueDifference::Declaration, "clause parameter declaration belongs to another checked package"));
                }
                context
                    .index_entry(
                        request_index,
                        "retain checked clause parameter read key",
                        filament_contract_model::CheckedTraversalFootprint {
                            logical_units: 1,
                            owned_bytes: std::mem::size_of::<CheckedNodeId>() as u128,
                        },
                    )
                    .map_err(EntryValueCheckError::Stopped)?;
                expression_parameters.insert(declaration.clone());
                if kind == EntryUseKind::Postcondition {
                    continue;
                }
                (declaration.clone(), Some(position), None)
            }
            ClauseInputSide::Pre | ClauseInputSide::Current => {
                let declaration = input
                    .declaring_node_id
                    .clone()
                    .ok_or_else(|| mismatch(EntryValueDifference::FieldOwner, "checked receiver input lacks declaring type identity"))?;
                context
                    .index_entry(
                        request_index,
                        "retain checked clause field read key",
                        filament_contract_model::CheckedTraversalFootprint {
                            logical_units: 1,
                            owned_bytes: std::mem::size_of::<CheckedNodeId>() as u128
                                + input.name.len() as u128,
                        },
                    )
                    .map_err(EntryValueCheckError::Stopped)?;
                expression_fields.insert((declaration.clone(), input.name.clone()));
                if kind == EntryUseKind::Postcondition {
                    continue;
                }
                (declaration.clone(), None, Some(declaration))
            }
            ClauseInputSide::Result => {
                // The first proof-job slice compares the admitted operation inputs. A result is
                // produced by the linked implementation and is not an FSL entry-value slot.
                continue;
            }
        };
        let expected_occurrence = if position.is_some() {
            Some(parameter_occurrence_for_clause(
                context,
                request_index,
                package,
                occurrence,
                &declaration,
            )?)
        } else {
            None
        };
        let (owner, owner_occurrence) = resolve_declaration_occurrence(
            context,
            request_index,
            job,
            &declaration,
            expected_occurrence.as_ref(),
        )?;
        let leaf_members = match input.leaf {
            ClauseLeaf::Whole if declaring_type.is_some() => vec![input.name.clone()],
            ClauseLeaf::Whole => Vec::new(),
            ClauseLeaf::Presence | ClauseLeaf::Payload(_) => {
                return Err(mismatch(
                    EntryValueDifference::Members,
                    "the typed clause reader exposed an option leaf without an admitted member path",
                ));
            }
        };
        let expression_read = true;
        let draw = kind == EntryUseKind::Postcondition;
        let read = CodegenEntryRead {
            owner,
            declaration,
            occurrence: owner_occurrence,
            name: input.name.clone(),
            position,
            anchor: position.map(|_| anchor.clone()),
            declaring_type,
            members: leaf_members,
            domain: if input.boolean {
                CodegenEntryDomain::Boolean
            } else {
                CodegenEntryDomain::Integer {
                    lower: input.lower,
                    upper: input.upper,
                }
            },
            expression_read,
            draw,
        };
        charge_codegen_entry(context, request_index, &read)?;
        output.push(read);
    }
    if kind == EntryUseKind::Postcondition {
        let CheckedTerm::OperationAnchorBody(anchor_body) = package
            .term(&anchor)
            .ok_or_else(|| mismatch(EntryValueDifference::Declaration, "operation anchor is absent"))?
        else {
            return Err(mismatch(EntryValueDifference::Declaration, "operation anchor is not an anchor body"));
        };
        let [context_term, operation_term, _] = crate::core::ir::checked_term::bound_members(
            &anchor_body.members,
            ["context", "operation", "frame"],
        )
        .ok_or_else(|| mismatch(EntryValueDifference::Declaration, "operation anchor fields are malformed"))?;
        let context_node = reference(context_term)
            .ok_or_else(|| mismatch(EntryValueDifference::Declaration, "operation context is not a reference"))?;
        let operation_name = crate::core::ir::checked_term::literal(
            operation_term,
            filament_contract_model::LiteralKind::Text,
        )
        .ok_or_else(|| mismatch(EntryValueDifference::Declaration, "operation anchor name is not text"))?;
        let operations = context
            .model_operations(request_index, package, context_node)
            .map_err(EntryValueCheckError::Stopped)?
            .map_err(|_| mismatch(EntryValueDifference::Declaration, "operation signature census refused"))?;
        let mut operation = None;
        for candidate in operations.operations() {
            context
                .work(request_index, "select checked operation signature", 1)
                .map_err(EntryValueCheckError::Stopped)?;
            if candidate.name() == operation_name && operation.replace(candidate).is_some() {
                return Err(mismatch(EntryValueDifference::ParameterPosition, "operation signature is ambiguous"));
            }
        }
        let operation = operation
            .ok_or_else(|| mismatch(EntryValueDifference::ParameterPosition, "operation signature is absent"))?;
        if operation.parameters().len() != operation_parameters.len() {
            return Err(mismatch(EntryValueDifference::ParameterPosition, "clause binders do not cover the operation signature"));
        }
        for ((name, position, declaration), signature) in operation_parameters.iter().zip(operation.parameters()) {
            context
                .work(request_index, "project postcondition parameter draw", 1)
                .map_err(EntryValueCheckError::Stopped)?;
            if signature.name() != *name {
                return Err(mismatch(EntryValueDifference::ParameterPosition, "checked parameter order differs from clause binders"));
            }
            let member = signature
                .member_type()
                .ok_or_else(|| mismatch(EntryValueDifference::Domain, "checked parameter member type is unavailable"))?;
            let domain = match member {
                CheckedMemberType::Boolean => CodegenEntryDomain::Boolean,
                CheckedMemberType::IntRange { lower, upper } if lower <= upper => {
                    CodegenEntryDomain::Integer { lower: *lower, upper: *upper }
                }
                _ => return Err(mismatch(EntryValueDifference::Domain, "checked parameter type is outside the scalar proof-entry domain")),
            };
            let expected_occurrence = parameter_occurrence_for_clause(
                context,
                request_index,
                package,
                occurrence,
                declaration,
            )?;
            let (owner, occurrence) = resolve_declaration_occurrence(
                context,
                request_index,
                job,
                declaration,
                Some(&expected_occurrence),
            )?;
            let mut matching_input = None;
            for input in &input_facts {
                context
                    .work(request_index, "match checked expression read to parameter", 1)
                    .map_err(EntryValueCheckError::Stopped)?;
                if input.side == ClauseInputSide::Parameter && input.name == *name {
                    if matching_input.replace(input).is_some() {
                        return Err(mismatch(EntryValueDifference::ParameterPosition, "checked expression has an ambiguous parameter read"));
                    }
                }
            }
            if let Some(input) = matching_input {
                let input_domain = if input.boolean {
                    CodegenEntryDomain::Boolean
                } else {
                    CodegenEntryDomain::Integer { lower: input.lower, upper: input.upper }
                };
                if input_domain != domain {
                    return Err(mismatch(EntryValueDifference::Domain, "checked clause domain differs from checked signature domain"));
                }
            }
            let read = CodegenEntryRead {
                owner,
                declaration: (**declaration).clone(),
                occurrence,
                name: (*name).to_owned(),
                position: Some(*position),
                anchor: Some(anchor.clone()),
                declaring_type: None,
                members: Vec::new(),
                domain,
                expression_read: expression_parameters.contains(*declaration),
                draw: true,
            };
            charge_codegen_entry(context, request_index, &read)?;
            output.push(read);
        }

        let model_fields = package
            .model_object_fields_with_budget(
                context_node,
                &mut context.traversal(),
                GenerationContext::locus(request_index, "read postcondition receiver draw layout"),
            )
            .map_err(|error| match error {
                filament_contract_model::CheckedModelFieldReadError::Budget(stop)
                | filament_contract_model::CheckedModelFieldReadError::Compare(
                    filament_contract_model::CheckedNodeComparisonError::Budget(stop),
                ) => EntryValueCheckError::Stopped(stop),
                _ => mismatch(EntryValueDifference::FieldOwner, "receiver model field table is unavailable"),
            })?;
        for field in model_fields.fields() {
            context
                .work(request_index, "project postcondition receiver field draw", 1)
                .map_err(EntryValueCheckError::Stopped)?;
            let declaring_type = field.declaring_node_id().clone();
            let (owner, occurrence) = resolve_declaration_occurrence(
                context,
                request_index,
                job,
                &declaring_type,
                None,
            )?;
            let member = field
                .member_type()
                .ok_or_else(|| mismatch(EntryValueDifference::Domain, "receiver field member type is unavailable"))?
                .read(
                    &mut context.traversal(),
                    GenerationContext::locus(request_index, "read receiver field proof-entry domain"),
                )
                .map_err(EntryValueCheckError::Stopped)?;
            let domain = match member {
                CheckedMemberTypeView::Boolean => CodegenEntryDomain::Boolean,
                CheckedMemberTypeView::IntRange { lower, upper } if lower <= upper => {
                    CodegenEntryDomain::Integer { lower, upper }
                }
                _ => return Err(mismatch(EntryValueDifference::Domain, "receiver field type is outside the scalar proof-entry domain")),
            };
            let name = field.name().to_owned();
            let read = CodegenEntryRead {
                owner,
                declaration: declaring_type.clone(),
                occurrence,
                name: name.clone(),
                position: None,
                anchor: None,
                declaring_type: Some(declaring_type.clone()),
                members: vec![name.clone()],
                domain,
                expression_read: expression_fields.contains(&(declaring_type, name)),
                draw: true,
            };
            charge_codegen_entry(context, request_index, &read)?;
            output.push(read);
        }
    }
    Ok(output)
}

fn charge_codegen_entry(
    context: &mut GenerationContext<'_>,
    request_index: usize,
    entry: &CodegenEntryRead<'_>,
) -> Result<(), EntryValueCheckError> {
    let owned_bytes = entry
        .members
        .iter()
        .map(|member| member.len() as u128)
        .sum::<u128>()
        + std::mem::size_of::<CodegenEntryRead<'_>>() as u128
        + std::mem::size_of::<CheckedNodeId>() as u128
        + std::mem::size_of::<CheckedOccurrence>() as u128;
    context
        .index_entry(
            request_index,
            "retain independent checked proof entry",
            filament_contract_model::CheckedTraversalFootprint {
                logical_units: 1,
                owned_bytes,
            },
        )
        .map_err(EntryValueCheckError::Stopped)
}

/// Resolve a parameter's declaration occurrence within the selected checked clause's source
/// region. Parameter identities are shared across clause uses, so a whole-document lookup is
/// ambiguous; this mirrors FSL's source-owned selection without consulting the FSL EntryValues.
fn parameter_occurrence_for_clause(
    context: &mut GenerationContext<'_>,
    request_index: usize,
    package: &CheckedPackageV2,
    selected: &RequirementOccurrence,
    declaration: &CheckedNodeId,
) -> Result<CheckedOccurrence, EntryValueCheckError> {
    use filament_contract_model::CheckedOccurrenceRole;

    let mismatch = |codegen_projection: String| EntryValueCheckError::Difference(EntryValueMismatch {
        difference: EntryValueDifference::Declaration,
        fsl_projection: format!("parameter declaration={declaration:?} at {:?}", selected.node_id),
        codegen_projection,
    });
    if declaration.package.as_ref() != package.name() {
        return Err(mismatch("parameter declaration is outside the selected clause owner".to_owned()));
    }
    let mut selected_regions = None;
    for row in package.source_map() {
        context
            .work(request_index, "find selected clause source-map occurrence", 1)
            .map_err(EntryValueCheckError::Stopped)?;
        if row.node_id == selected.node_id
            && row.role == selected.role
            && row.ordinal == selected.ordinal
        {
            if selected_regions.replace(row.regions.as_slice()).is_some() {
                return Err(mismatch("selected clause occurrence has duplicate source-map rows".to_owned()));
            }
        }
    }
    let selected_regions = selected_regions
        .ok_or_else(|| mismatch("selected clause occurrence has no source-map row".to_owned()))?;
    let mut selected_row: Option<&filament_contract_model::CheckedSourceMapEntry> = None;
    for row in package.source_map() {
        context
            .work(request_index, "find parameter source-map occurrence", 1)
            .map_err(EntryValueCheckError::Stopped)?;
        if row.node_id != *declaration || row.role != CheckedOccurrenceRole::Expression {
            continue;
        }
        let mut within_clause = true;
        for region in &row.regions {
            context
                .work(request_index, "scope parameter occurrence to selected clause", 1)
                .map_err(EntryValueCheckError::Stopped)?;
            let mut contained = false;
            for clause_region in selected_regions {
                context
                    .work(request_index, "compare parameter and clause source regions", 1)
                    .map_err(EntryValueCheckError::Stopped)?;
                if region.source == clause_region.source
                    && region.start >= clause_region.start
                    && region.end <= clause_region.end
                {
                    contained = true;
                    break;
                }
            }
            if !contained {
                within_clause = false;
                break;
            }
        }
        if !within_clause {
            continue;
        }
        match selected_row {
            None => selected_row = Some(row),
            Some(current) if row.ordinal < current.ordinal => selected_row = Some(row),
            Some(current) if row.ordinal == current.ordinal => {
                return Err(mismatch("multiple parameter occurrences share the selected ordinal".to_owned()));
            }
            Some(_) => {}
        }
    }
    let row = selected_row
        .ok_or_else(|| mismatch("parameter has no source occurrence within the selected clause".to_owned()))?;
    Ok(CheckedOccurrence {
        role: row.role.clone(),
        ordinal: row.ordinal,
    })
}

fn resolve_declaration_occurrence<'a>(
    context: &mut GenerationContext<'_>,
    request_index: usize,
    job: &'a ProofJob<'_>,
    declaration: &CheckedNodeId,
    expected_occurrence: Option<&CheckedOccurrence>,
) -> Result<(&'a CheckedPackageV2, CheckedOccurrence), EntryValueCheckError> {
    let mut owner = None;
    for package in std::iter::once(job.package()).chain(job.dependencies()) {
        context
            .work(request_index, "resolve checked declaration package", 1)
            .map_err(EntryValueCheckError::Stopped)?;
        if package.name() != declaration.package.as_ref() {
            continue;
        }
        for node in &package.resolved_graph().nodes {
            context
                .work(request_index, "resolve checked declaration node", 1)
                .map_err(EntryValueCheckError::Stopped)?;
            if node.node_id == *declaration && owner.replace(package).is_some() {
                return Err(EntryValueCheckError::Difference(EntryValueMismatch {
                    difference: EntryValueDifference::Declaration,
                    fsl_projection: format!("declaration={declaration:?}"),
                    codegen_projection: "multiple admitted owner packages contain the declaration".to_owned(),
                }));
            }
        }
    }
    let owner = owner.ok_or_else(|| EntryValueCheckError::Difference(EntryValueMismatch {
        difference: EntryValueDifference::Declaration,
        fsl_projection: format!("declaration={declaration:?}"),
        codegen_projection: "declaration is absent from the admitted package closure".to_owned(),
    }))?;
    let mut node_match = None;
    for node in &owner.resolved_graph().nodes {
        context
            .work(request_index, "read checked declaration occurrences", 1)
            .map_err(EntryValueCheckError::Stopped)?;
        if node.node_id == *declaration {
            if node_match.replace(node).is_some() {
                return Err(EntryValueCheckError::Difference(EntryValueMismatch {
                    difference: EntryValueDifference::Declaration,
                    fsl_projection: format!("declaration={declaration:?}"),
                    codegen_projection: "duplicate declaration node in owner package".to_owned(),
                }));
            }
        }
    }
    let node = node_match.ok_or_else(|| EntryValueCheckError::Difference(EntryValueMismatch {
        difference: EntryValueDifference::Declaration,
        fsl_projection: format!("declaration={declaration:?}"),
        codegen_projection: "owner package has no matching declaration node".to_owned(),
    }))?;
    let mut selected_occurrence = None;
    match &node.owner {
        Some(CheckedNodeOwner::Model { .. }) => {
            if node.occurrences.len() != 1 {
                return Err(EntryValueCheckError::Difference(EntryValueMismatch {
                    difference: EntryValueDifference::Declaration,
                    fsl_projection: format!("declaration={declaration:?}"),
                    codegen_projection: "model-owned declaration does not have one generated occurrence".to_owned(),
                }));
            }
            for occurrence in &node.occurrences {
                context
                    .work(request_index, "resolve generated declaration occurrence", 1)
                    .map_err(EntryValueCheckError::Stopped)?;
                if occurrence.role == filament_contract_model::CheckedOccurrenceRole::Generated
                    && occurrence.ordinal == 0
                {
                    selected_occurrence = Some(occurrence.clone());
                }
            }
        }
        _ => {
            for occurrence in &node.occurrences {
                context
                    .work(request_index, "resolve source declaration occurrence", 1)
                    .map_err(EntryValueCheckError::Stopped)?;
                if expected_occurrence.is_some_and(|expected| expected != occurrence) {
                    continue;
                }
                let mut source_match = false;
                for source in owner.source_map() {
                    context
                        .work(request_index, "match checked declaration source map", 1)
                        .map_err(EntryValueCheckError::Stopped)?;
                    if source.node_id == *declaration
                        && source.role == occurrence.role
                        && source.ordinal == occurrence.ordinal
                    {
                        if source_match {
                            return Err(EntryValueCheckError::Difference(EntryValueMismatch {
                                difference: EntryValueDifference::Declaration,
                                fsl_projection: format!("declaration={declaration:?}"),
                                codegen_projection: "duplicate source-map entry for declaration occurrence".to_owned(),
                            }));
                        }
                        source_match = true;
                    }
                }
                if source_match && selected_occurrence.replace(occurrence.clone()).is_some() {
                    return Err(EntryValueCheckError::Difference(EntryValueMismatch {
                        difference: EntryValueDifference::Declaration,
                        fsl_projection: format!("declaration={declaration:?}"),
                        codegen_projection: "source declaration has multiple mapped occurrences".to_owned(),
                    }));
                }
            }
        }
    }
    let Some(occurrence) = selected_occurrence else {
        let owner_kind = match &node.owner {
            Some(CheckedNodeOwner::Source { .. }) => "source",
            Some(CheckedNodeOwner::ModelRoot { .. }) => "model-root",
            Some(CheckedNodeOwner::Model { .. }) => "model",
            None => "absent",
        };
        return Err(EntryValueCheckError::Difference(EntryValueMismatch {
            difference: EntryValueDifference::Declaration,
            fsl_projection: format!("declaration={declaration:?}"),
            codegen_projection: format!(
                "declaration occurrence is absent under its owning-document rule; owner={owner_kind}; occurrences={}",
                node.occurrences.len()
            ),
        }));
    };
    Ok((owner, occurrence))
}

fn domain_matches(actual: &CodegenEntryDomain, expected: &EntryValueDomain) -> bool {
    match (actual, expected) {
        (CodegenEntryDomain::Boolean, EntryValueDomain::Boolean) => true,
        (
            CodegenEntryDomain::Integer { lower, upper },
            EntryValueDomain::Integer {
                bounds: Some(bounds),
            },
        ) => {
            bounds.lower().to_string().parse::<i128>().ok() == Some(*lower)
                && bounds.upper().to_string().parse::<i128>().ok() == Some(*upper)
        }
        _ => false,
    }
}

fn fsl_summary(entry: &fsl_package::EntryValue) -> String {
    match entry.slot() {
        EntryValueSlot::Parameter {
            name,
            position,
            anchor,
            declaration,
        } => format!(
            "parameter(name={},position={position},anchor={},declaration={}#{})",
            bounded_text(name, 80),
            anchor
                .as_ref()
                .map(|anchor| format!("{}#{}", bounded_text(&anchor.package, 80), anchor.ordinal))
                .unwrap_or_else(|| "none".to_owned()),
            bounded_text(&declaration.package, 80),
            declaration.ordinal,
        ),
        EntryValueSlot::Field {
            name,
            declaring_type,
        } => format!(
            "field(name={},declaring_type={}#{})",
            bounded_text(name, 80),
            bounded_text(&declaring_type.package, 80),
            declaring_type.ordinal,
        ),
    }
}

fn codegen_summary(entry: &CodegenEntryRead<'_>) -> String {
    let members = entry
        .members
        .iter()
        .take(8)
        .map(|member| bounded_text(member, 48))
        .collect::<Vec<_>>();
    format!(
        "{}(name={},owner={},declaration={}#{},position={:?},anchor={:?},declaring_type={:?},members={:?},domain={:?},read={},draw={})",
        if entry.position.is_some() { "parameter" } else { "field" },
        bounded_text(&entry.name, 80),
        bounded_text(entry.owner.name(), 80),
        bounded_text(&entry.declaration.package, 80),
        entry.declaration.ordinal,
        entry.position,
        entry.anchor.as_ref().map(|id| (&id.package, id.ordinal)),
        entry.declaring_type.as_ref().map(|id| (&id.package, id.ordinal)),
        members,
        entry.domain,
        entry.expression_read,
        entry.draw,
    )
}

fn bounded_text(text: &str, max_chars: usize) -> String {
    let mut chars = text.chars();
    let mut clipped = chars.by_ref().take(max_chars).collect::<String>();
    if chars.next().is_some() {
        clipped.push_str("…");
    }
    clipped
}

/// Resolve the declaration in the already admitted, ordered owner closure while charging each
/// package, node, occurrence and source-map check to the generation request's original ledger.
fn resolve_owner<'a>(
    context: &mut GenerationContext<'_>,
    request_index: usize,
    job: &'a ProofJob<'_>,
    declaration: &CheckedNodeId,
    occurrence: &CheckedOccurrence,
) -> Result<&'a CheckedPackageV2, EntryValueCheckError> {
    let (owner, actual_occurrence) =
        resolve_declaration_occurrence(context, request_index, job, declaration, Some(occurrence))?;
    if actual_occurrence != *occurrence {
        return Err(EntryValueCheckError::Difference(EntryValueMismatch {
            difference: EntryValueDifference::Declaration,
            fsl_projection: format!("declaration={declaration:?}; occurrence={occurrence:?}"),
            codegen_projection: format!("owner-specific occurrence={actual_occurrence:?}"),
        }));
    }
    Ok(owner)
}

/// Meaning of FSL's `EntryValue::read` for the selected operation clause.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum EntryUseKind {
    /// Precondition projections select expression reads.
    Precondition,
    /// Postcondition projections select the draw layout; expression reads are compared
    /// separately because all postcondition entry slots can be marked as drawn.
    Postcondition,
    /// Invariant clause expression reads, separated from per-operation preservation draws.
    Invariant,
}
