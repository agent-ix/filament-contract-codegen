// SPDX-License-Identifier: AGPL-3.0-or-later
//! FR-021-AC-44 and AC-46: the Kani-harness entry (IR-1244).
//!
//! The strict reader, FSL's acquisition and callable selection run here, on the host, over the
//! unit's retained bytes. Their outputs are emitted as literal descriptors; the emitted crate's
//! `cfg(kani)` items rebuild the prepared function from them with the genuine constructors and
//! run the generated body, so the proof never links the reader or the FSL compiler.

use filament_contract_model::{
    ApplicationOperator, CheckedNodeId, CheckedPackageV2, CheckedPackageV2BudgetedReadResult,
    CheckedTerm,
};
use filament_exact::{Bounds, Presence, StorageBudget, ValueLimits};
use fsl_replay_engine::application::NominalDeclaration;
use ix_trace_rs::implements;

mod inputs;
pub use inputs::{
    KaniBodyResources, KaniFunctionRequest, KaniFunctionSource, KaniHarnessInputRefusal,
    KaniLibraryDivision, KaniLibraryInput, KaniReaderDependency, KaniReaderEvidence,
    KaniSourceUnit, BODY_STORAGE_BYTES, BODY_VALUE_LIMITS,
};

use super::kani_descriptor::{node_key, value_type};
use super::owner_path::{
    acquire_checked_source, checked_composite_declarations, checked_function_declarations,
    select_checked_callable,
};
use super::owner_render::{self, HEADER};
use super::{
    application_arguments, binding_value, reference_in_graph, source_body_indices,
    BinaryIntegerOperator, EqualityOperatorKind, Graph, EXACT_FUNCTION_CRATE_NAME,
};
use crate::core::artifact::{Artifact, MAX_ARTIFACT_BYTES, MAX_GENERATED_SOURCE_BYTES};
use crate::core::ir::frame::application_identity;
use crate::core::naming::bounded_readable_component;
use crate::core::profile::function_oracle_crate_manifest;
use crate::oracle::claim::{KaniUnsupportedReason, OracleGenerationError};

/// One emitted Kani function harness crate.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct KaniFunctionHarness {
    /// Symbol suffix of the emitted `body_{symbol}` module and `kani_factory_{symbol}`.
    pub symbol: String,
    /// Manifest, generated Rust, and the original inputs for the host differential.
    pub artifacts: Vec<Artifact>,
}

enum SelectedBody {
    Scalar(BinaryIntegerOperator),
    Equality(EqualityOperatorKind),
    Call,
}

fn scalar_operator(identity: &str) -> Option<BinaryIntegerOperator> {
    match identity {
        "filament.op.integer.add" => Some(BinaryIntegerOperator::Add),
        "filament.op.integer.sub" => Some(BinaryIntegerOperator::Subtract),
        "filament.op.integer.mul" => Some(BinaryIntegerOperator::Multiply),
        _ => None,
    }
}

fn equality_operator(identity: &str) -> Option<EqualityOperatorKind> {
    match identity {
        "filament.op.integer.eq" | "filament.op.boolean.eq" | "filament.op.structural.eq" => {
            Some(EqualityOperatorKind::Equal)
        }
        "filament.op.integer.ne" | "filament.op.boolean.ne" | "filament.op.structural.ne" => {
            Some(EqualityOperatorKind::NotEqual)
        }
        _ => None,
    }
}

fn unsupported(reason: KaniUnsupportedReason) -> OracleGenerationError {
    OracleGenerationError::KaniUnsupportedBody { reason }
}

fn has_composite_equality_operand(
    selection: &fsl_replay_engine::application::CallableSelection,
) -> bool {
    selection
        .signature()
        .parameters()
        .iter()
        .any(contains_composite_value_type)
}

fn contains_composite_value_type(value_type: &filament_exact::ValueType) -> bool {
    let mut pending = vec![value_type];
    while let Some(value_type) = pending.pop() {
        match value_type {
            filament_exact::ValueType::Composite(_) => return true,
            filament_exact::ValueType::Option(payload) => pending.push(payload.payload()),
            filament_exact::ValueType::Collection(collection) => pending.push(collection.element()),
            filament_exact::ValueType::Map(map) => {
                pending.push(map.key());
                pending.push(map.values());
            }
            filament_exact::ValueType::Boolean
            | filament_exact::ValueType::Integer
            | filament_exact::ValueType::Int(_)
            | filament_exact::ValueType::Rational(_)
            | filament_exact::ValueType::Decimal(_)
            | filament_exact::ValueType::Float(_)
            | filament_exact::ValueType::Quantity(_)
            | filament_exact::ValueType::BoundedQuantity(_)
            | filament_exact::ValueType::Text(_)
            | filament_exact::ValueType::String
            | filament_exact::ValueType::Bytes
            | filament_exact::ValueType::JsonObject
            | filament_exact::ValueType::ClockReference
            | filament_exact::ValueType::Uuid
            | filament_exact::ValueType::Timestamp
            | filament_exact::ValueType::Enum(_)
            | filament_exact::ValueType::Reference(_)
            | filament_exact::ValueType::Population(_)
            | filament_exact::ValueType::CarriedQuantity(_) => {}
        }
    }
    false
}

/// Classify the selected function's body from the reader's admitted graph alone.
fn classify_selected_body(
    package: &CheckedPackageV2,
    function: &CheckedNodeId,
    bounds: &Bounds,
    storage: &StorageBudget,
) -> Result<SelectedBody, OracleGenerationError> {
    let graph =
        Graph::from_checked(package, bounds, storage).map_err(super::checked_graph_error)?;
    let body = graph
        .term(function)
        .and_then(|term| binding_value(term, "body"))
        .and_then(|term| reference_in_graph(term, &graph))
        .and_then(|body| graph.term(body))
        .ok_or(unsupported(KaniUnsupportedReason::BodyShape))?;
    if matches!(
        body,
        CheckedTerm::Application {
            operator: ApplicationOperator::Call,
            ..
        }
    ) {
        return Ok(SelectedBody::Call);
    }
    let identity =
        application_identity(body).ok_or(unsupported(KaniUnsupportedReason::BodyShape))?;
    if !application_arguments(body).is_some_and(|arguments| arguments.len() == 2) {
        return Err(unsupported(KaniUnsupportedReason::BodyShape));
    }
    scalar_operator(identity)
        .map(SelectedBody::Scalar)
        .or_else(|| equality_operator(identity).map(SelectedBody::Equality))
        .ok_or(unsupported(KaniUnsupportedReason::BodyShape))
}

fn presence(value: Presence) -> &'static str {
    match value {
        Presence::Required => "exact::Presence::Required",
        Presence::Optional => "exact::Presence::Optional",
    }
}

fn types(values: &[filament_exact::ValueType]) -> Result<String, OracleGenerationError> {
    Ok(values
        .iter()
        .map(value_type)
        .collect::<Result<Vec<_>, _>>()?
        .join(", "))
}

/// One reachable declaration as a literal descriptor: key, qualified name, form, members and
/// the final `node()` key `seal_union_verified` needs.
fn declaration_descriptor(view: &NominalDeclaration) -> Result<String, OracleGenerationError> {
    use fsl_replay_engine::application::{
        NominalDeclarationForm as Form, NominalDeclarationMember as Member,
    };
    let mut members = Vec::with_capacity(view.members().len());
    for member in view.members() {
        members.push(match (view.form(), member) {
            (
                Form::Record,
                Member::RecordField {
                    identifier,
                    value_type: field_type,
                    presence: field_presence,
                },
            ) => format!(
                "({:?}, {}, {})",
                identifier.as_str(),
                value_type(field_type)?,
                presence(*field_presence)
            ),
            (
                Form::Tuple,
                Member::TuplePosition {
                    value_type: position,
                    ..
                },
            ) => value_type(position)?,
            (
                Form::Union,
                Member::UnionMember {
                    member, payload, ..
                },
            ) => format!(
                "({:?}, {}, vec![{}])",
                member.identifier(),
                node_key(member.declaration())?,
                types(payload)?
            ),
            _ => return Err(OracleGenerationError::InvalidPlanState),
        });
    }
    let shape = match view.form() {
        Form::Record => "Record",
        Form::Tuple => "Tuple",
        Form::Union => "Union",
    };
    let name = view
        .qualified_name()
        .iter()
        .map(filament_exact::Identifier::as_str)
        .collect::<Vec<_>>()
        .join(".");
    Ok(format!(
        "DeclarationDescriptor {{ key: {}, name: {name:?}, node: {}, shape: ShapeDescriptor::{shape}(vec![{}]) }}",
        node_key(view.key())?,
        node_key(view.node())?,
        members.join(", ")
    ))
}

fn single_segment_name(qualified: &[Box<str>]) -> Option<String> {
    match qualified {
        [only] => Some(only.to_string()),
        _ => None,
    }
}

fn body_index(
    indices: &std::collections::BTreeMap<&CheckedNodeId, usize>,
    function: &CheckedNodeId,
) -> Result<usize, OracleGenerationError> {
    indices
        .get(function)
        .copied()
        .ok_or(unsupported(KaniUnsupportedReason::SourceIndex))
}

/// The value limits of a rebuilt body as the field initializers of a `ValueLimits` literal.
pub(in crate::oracle::function) fn body_limit_fields() -> String {
    let ValueLimits {
        integer_bits,
        decimal_digits,
        scale_expansion,
        text_input_bytes,
        text_scalars,
        normalized_scalars,
        unit_edges,
        value_occurrences,
    } = BODY_VALUE_LIMITS;
    format!(
        "integer_bits: {integer_bits}, decimal_digits: {decimal_digits}, scale_expansion: {scale_expansion}, text_input_bytes: {text_input_bytes}, text_scalars: {text_scalars}, normalized_scalars: {normalized_scalars}, unit_edges: {unit_edges}, value_occurrences: {value_occurrences}"
    )
}

/// Render the generation-time `Cancel` as a fresh `Cancel::new()`, cancelled with the same cause
/// when it already is. A `Cancel::observing` link to a caller's cancel cannot be recovered from
/// the value and is not rendered: the emitted source is then an uncancelled `Cancel::new()`, so
/// the proof models only the uncancelled and the already-cancelled states.
fn cancel_source(cancel: Option<filament_exact::CancelCause>) -> String {
    let cause = cancel.map(|cause| match cause {
        filament_exact::CancelCause::Requested => "Requested",
        filament_exact::CancelCause::Deadline => "Deadline",
    });
    match cause {
        None => "exact::Cancel::new()".to_owned(),
        Some(cause) => format!(
            "{{ let cancel = exact::Cancel::new(); cancel.cancel(exact::CancelCause::{cause}); cancel }}"
        ),
    }
}

/// Proceed only on the reader's `Admitted` result; each other result is its own typed refusal.
fn admitted_package(
    result: CheckedPackageV2BudgetedReadResult,
) -> Result<Box<CheckedPackageV2>, OracleGenerationError> {
    match result {
        CheckedPackageV2BudgetedReadResult::Admitted(package) => Ok(package),
        CheckedPackageV2BudgetedReadResult::Refused(refusal) => {
            Err(OracleGenerationError::KaniReaderRefused(Box::new(refusal)))
        }
        CheckedPackageV2BudgetedReadResult::Incomplete(incomplete) => Err(
            OracleGenerationError::KaniReaderIncomplete(Box::new(incomplete)),
        ),
        CheckedPackageV2BudgetedReadResult::CatalogUnavailable(error) => Err(
            OracleGenerationError::KaniReaderCatalogUnavailable(Box::new(error)),
        ),
        CheckedPackageV2BudgetedReadResult::Stopped(stop) => {
            Err(OracleGenerationError::KaniReaderStopped(stop))
        }
    }
}

fn host_payload(request: &KaniFunctionRequest) -> Result<String, OracleGenerationError> {
    let payload = serde_json::to_string(request)
        .map_err(|_| OracleGenerationError::KaniInputSerialization)?;
    if payload.len() > MAX_ARTIFACT_BYTES {
        return Err(OracleGenerationError::ArtifactTooLarge {
            bytes: payload.len(),
            limit: MAX_ARTIFACT_BYTES,
        });
    }
    // Serialization does not have the host decoder's nesting limit. Check the
    // exact payload before constructing any reader or acquisition inputs.
    KaniFunctionRequest::from_embedded(&payload)
        .map_err(|_| OracleGenerationError::KaniInputDecoding)?;
    Ok(payload)
}

/// Derive the pre-decoded prepared function for one function body through the genuine reader,
/// acquisition, selection, declaration and prepared-function path, and emit it as literal
/// descriptors beside the generated body module.
///
/// # Errors
/// Each of the six AC-46 causes is its own typed refusal and emits nothing: a refused,
/// incomplete or catalog-unavailable read; any owner-path failure (acquisition, selection or
/// nominal-declaration reading, including the view-to-declaration conversion
/// `checked_composite_declarations` shared with the emitted `PreparedFunction::new`); a nested-call
/// body; and a body or name the harness cannot drive (`KaniUnsupportedBody`). The entry does not
/// run the emitted `PreparedFunction::new` on the host; that genuine construction is the
/// host differential of FR-021-AC-45.
#[implements("FR-021-AC-45", "FR-021-AC-46")]
pub fn generate_kani_function_harness(
    request: &KaniFunctionRequest,
    bounds: &Bounds,
    storage: &StorageBudget,
) -> Result<KaniFunctionHarness, OracleGenerationError> {
    let payload = host_payload(request)?;
    let input_refusal = |cause| OracleGenerationError::KaniInputRefused(Box::new(cause));
    let package = admitted_package(request.read(bounds, storage).map_err(input_refusal)?)?;
    let package: &CheckedPackageV2 = &package;
    let owner_path = |error: super::owner_path::CheckedFunctionError| match error {
        super::owner_path::CheckedFunctionError::Stopped(stop)
        | super::owner_path::CheckedFunctionError::FacadeLookup(
            fsl_replay_engine::application::CallableLookupRefusal::Stopped(stop),
        )
        | super::owner_path::CheckedFunctionError::NominalDeclaration(
            fsl_replay_engine::application::NominalDeclarationRefusal::Stopped(stop),
        )
        | super::owner_path::CheckedFunctionError::NestedCallSiteRefused(
            fsl_replay_engine::application::NestedCallSiteRefusal::Stopped(stop),
        ) => OracleGenerationError::Stopped(stop),
        error => OracleGenerationError::KaniOwnerPathRefused { code: error.code() },
    };
    // A retained cancel cause is the state the proof runs the body under. Generation itself is
    // stopped by the caller's handle only.
    let mut acquisition = request.source.body_resources.rebuild();
    acquisition.bounds = Bounds::new(BODY_VALUE_LIMITS, bounds.cancel().clone());
    let acquired = request
        .source
        .with_checked(acquisition, |source| {
            acquire_checked_source(package, &source).map_err(owner_path)
        })
        .map_err(input_refusal)??;
    let selection = select_checked_callable(
        package,
        package,
        &request.function,
        &acquired,
        bounds,
        storage,
    )
    .map_err(owner_path)?;
    let body = classify_selected_body(package, &request.function, bounds, storage)?;
    if matches!(body, SelectedBody::Call) {
        return Err(OracleGenerationError::KaniNestedCallBody {
            function: request.function.clone(),
        });
    }
    if matches!(body, SelectedBody::Equality(_)) && has_composite_equality_operand(&selection) {
        return Err(unsupported(
            KaniUnsupportedReason::CompositeEqualityProofUnavailable,
        ));
    }
    let owner = checked_function_declarations(package, &acquired, &selection, bounds, storage)
        .map_err(owner_path)?;
    checked_composite_declarations(&owner, bounds, storage).map_err(owner_path)?;

    let graph =
        Graph::from_checked(package, bounds, storage).map_err(super::checked_graph_error)?;
    let name = graph
        .node(&request.function)
        .and_then(|node| node.declaration.as_ref())
        .and_then(|declaration| single_segment_name(&declaration.qualified_name))
        .ok_or(unsupported(KaniUnsupportedReason::QualifiedName))?;
    let index = body_index(
        &source_body_indices(package, bounds, storage)?,
        &request.function,
    )?;
    let json_name =
        serde_json::to_string(&name).map_err(|_| OracleGenerationError::InvalidPlanState)?;
    let origin = format!(
        "sv::location::ExpressionOwner::Body {{ function: {json_name}.to_owned(), index: {index} }}"
    );
    let symbol = bounded_readable_component(&name);

    let item = match body {
        SelectedBody::Call => {
            return Err(OracleGenerationError::KaniNestedCallBody {
                function: request.function.clone(),
            });
        }
        SelectedBody::Scalar(operator) => {
            owner_render::scalar_item(&symbol, &request.function, operator, &origin)?
        }
        SelectedBody::Equality(operator) => {
            owner_render::equality_item(&symbol, &request.function, operator, &origin)?
        }
    };

    let declarations = owner
        .iter()
        .map(declaration_descriptor)
        .collect::<Result<Vec<_>, _>>()?
        .join(", ");
    let resources = request.source.body_resources;
    let factory = format!(
        r#"
#[cfg(kani)]
fn descriptor_resources() -> CheckedFunctionResources {{
    CheckedFunctionResources {{
        environment_limits: sv::declaration::TypeEnvironmentLimits {{ ancestor_steps: {ancestor_steps} }},
        bounds: exact::Bounds::new(exact::ValueLimits {{ {limits} }}, {cancel}),
        storage: exact::StorageBudget::new(exact::StorageClass::Workspace, {storage_bytes}),
    }}
}}

#[cfg(kani)]
fn descriptor_prepared(resources: &CheckedFunctionResources) -> PreparedFunction {{
    let (bounds, storage) = (&resources.bounds, &resources.storage);
    PreparedFunction::from_descriptors(
        vec![{declarations}],
        vec![{parameters}],
        {result},
        sv::location::ExpressionLocation::root({origin}),
        resources.environment_limits,
        bounds,
        storage,
    )
}}

/// The prepared function rebuilt from the emitted literal descriptors for the proof.
#[cfg(kani)]
pub fn kani_factory_{symbol}() -> body_{symbol}::Factory {{
    body_{symbol}::Factory(std::sync::Arc::new(descriptor_prepared(&descriptor_resources())))
}}
"#,
        parameters = types(selection.signature().parameters())?,
        result = value_type(selection.signature().result())?,
        ancestor_steps = resources.ancestor_steps,
        cancel = cancel_source(resources.cancelled),
        limits = body_limit_fields(),
        storage_bytes = BODY_STORAGE_BYTES,
    );

    let subject = crate::core::provenance::node_subject(&request.function);
    let lib = crate::core::provenance::with_rust_header(
        format!("{HEADER}{item}{factory}"),
        std::iter::once(subject.as_str()),
    );
    if lib.len() > MAX_GENERATED_SOURCE_BYTES {
        return Err(OracleGenerationError::SourceTooLarge {
            bytes: lib.len(),
            limit: MAX_GENERATED_SOURCE_BYTES,
            setting: "cg.function.source_bytes",
        });
    }
    Ok(KaniFunctionHarness {
        symbol,
        artifacts: vec![
            Artifact::new(
                "Cargo.toml",
                function_oracle_crate_manifest(EXACT_FUNCTION_CRATE_NAME),
            ),
            Artifact::new("src/lib.rs", lib),
            Artifact::new(
                "src/application_support.rs",
                include_str!("application_support.rs"),
            ),
            Artifact::new("src/function-inputs.json", payload),
        ],
    })
}

/// Derive the result location from the reader's own function declaration and source order.
#[doc(hidden)]
pub fn admitted_body_location(
    package: &CheckedPackageV2,
    function: &CheckedNodeId,
    bounds: &Bounds,
    storage: &StorageBudget,
) -> Result<Option<filament_semantic_value::location::ExpressionLocation>, OracleGenerationError> {
    use filament_semantic_value::location::{ExpressionLocation, ExpressionOwner};
    let graph =
        Graph::from_checked(package, bounds, storage).map_err(super::checked_graph_error)?;
    let Some(declaration) = graph
        .node(function)
        .and_then(|node| node.declaration.as_ref())
    else {
        return Ok(None);
    };
    let Some(function_name) = single_segment_name(&declaration.qualified_name) else {
        return Ok(None);
    };
    let Some(index) = source_body_indices(package, bounds, storage)?
        .get(function)
        .copied()
    else {
        return Ok(None);
    };
    Ok(Some(ExpressionLocation::root(ExpressionOwner::Body {
        function: function_name,
        index,
    })))
}

#[cfg(test)]
mod tests;
