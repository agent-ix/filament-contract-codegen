// SPDX-License-Identifier: AGPL-3.0-or-later
//! FR-021-AC-44 and AC-46: the Kani-harness entry (IR-1244).
//!
//! The strict reader, FSL's acquisition and callable selection run here, on the host, over the
//! unit's retained bytes. Their outputs are emitted as literal descriptors; the emitted crate's
//! `cfg(kani)` items rebuild the prepared function from them with the genuine constructors and
//! run the generated body, so the proof never links the reader or the FSL compiler.

use filament_contract_model::{
    ApplicationOperator, CheckedNodeId, CheckedPackageV2, CheckedPackageV2ReadResult, CheckedTerm,
    LiteralKind, OperationBody,
};
use filament_exact::{Integer, IntegerInterval, Presence, ValueType};
use fsl_replay_engine::application::NominalDeclaration;
use ix_trace_rs::implements;

mod inputs;
pub use inputs::{
    KaniBodyResources, KaniFunctionRequest, KaniFunctionSource, KaniHarnessInputRefusal,
    KaniLibraryDivision, KaniLibraryInput, KaniReaderDependency, KaniReaderEvidence,
    KaniSourceUnit,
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
use crate::core::profile::{function_oracle_crate_manifest, local_codegen_dependency_source};
use crate::oracle::checked_graph::CheckedGraph;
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
    AmountImplication,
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

fn is_amount_implication_signature(
    selection: &fsl_replay_engine::application::CallableSelection,
) -> bool {
    let lower = filament_exact::Integer::from(0_i64);
    let upper = filament_exact::Integer::from(1000_i64);
    matches!(
        selection.signature().parameters(),
        [filament_exact::ValueType::Int(domain)]
            if domain.lower() == &lower && domain.upper() == &upper
    ) && selection.signature().result() == &filament_exact::ValueType::Boolean
}

fn contains_composite_value_type(value_type: &filament_exact::ValueType) -> bool {
    let mut pending = vec![value_type];
    while let Some(value_type) = pending.pop() {
        match value_type {
            filament_exact::ValueType::Composite(_) => return true,
            filament_exact::ValueType::Option(payload) => pending.push(payload),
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
) -> Result<SelectedBody, OracleGenerationError> {
    let graph = Graph::from_checked(package);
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
        .or_else(|| {
            (identity == "filament.op.boolean.implies").then_some(SelectedBody::AmountImplication)
        })
        .ok_or(unsupported(KaniUnsupportedReason::BodyShape))
}

fn operation_body_function(
    package: &CheckedPackageV2,
    function: &CheckedNodeId,
) -> Result<Option<(String, CheckedNodeId)>, OracleGenerationError> {
    let Some(rows) = package.operation_body_rows() else {
        return Ok(None);
    };
    let mut selected = rows.iter().filter_map(|row| {
        matches!(&row.body, OperationBody::Function { node } if node == function)
            .then(|| (row.operation.to_string(), row.declaring.clone()))
    });
    let Some(identity) = selected.next() else {
        return Ok(None);
    };
    if selected.next().is_some() {
        return Err(OracleGenerationError::KaniOwnerPathRefused {
            code: super::owner_path::CheckedFunctionErrorCode::OwnerIdentityMismatch,
        });
    }
    Ok(Some(identity))
}

fn operation_subject_harness(
    request: &KaniFunctionRequest,
    package: &CheckedPackageV2,
    operation: &str,
    payload: String,
) -> Result<KaniFunctionHarness, OracleGenerationError> {
    if !matches!(
        classify_selected_body(package, &request.function)?,
        SelectedBody::AmountImplication
    ) {
        return Err(unsupported(KaniUnsupportedReason::BodyShape));
    }
    let subject = amount_implication_subject(package, &request.function)?;
    let subject_node = crate::core::provenance::node_subject(&request.function);
    let symbol = bounded_readable_component(operation);
    let body = owner_render::amount_implication_item(
        &symbol,
        &request.function,
        &format!(
            "sv::location::ExpressionOwner::Body {{ function: {operation:?}.to_owned(), index: 0 }}"
        ),
    )?;
    let parameter = ValueType::Int(
        IntegerInterval::new(Integer::from(0_i64), Integer::from(1000_i64))
            .map_err(|_| OracleGenerationError::InvalidPlanState)?,
    );
    let parameter = value_type(&parameter)?;
    let result = value_type(&ValueType::Boolean)?;
    let resources = request.source.body_resources;
    let factory = format!(
        r#"
#[cfg(any(kani, test))]
fn descriptor_resources() -> CheckedFunctionResources {{
    CheckedFunctionResources {{
        environment_limits: sv::declaration::TypeEnvironmentLimits {{ ancestor_steps: {ancestor_steps}, work_units: {work_units} }},
        cancel: {cancel},
    }}
}}

#[cfg(any(kani, test))]
fn descriptor_prepared(resources: &CheckedFunctionResources) -> PreparedFunction {{
    PreparedFunction::from_descriptors(
        vec![],
        vec![{parameter}],
        {result},
        sv::location::ExpressionLocation::root(sv::location::ExpressionOwner::Body {{ function: {operation:?}.to_owned(), index: 0 }}),
        resources.environment_limits,
        resources.cancel.clone(),
    )
}}

#[cfg(kani)]
pub fn kani_factory_{symbol}() -> body_{symbol}::Factory {{
    body_{symbol}::Factory(std::sync::Arc::new(descriptor_prepared(&descriptor_resources())))
}}
"#,
        ancestor_steps = resources.ancestor_steps,
        work_units = resources.work_units,
        cancel = cancel_source(resources.cancelled),
    );
    let lib = crate::core::provenance::with_rust_header(
        format!(
            "{}\n{}\n{}\n#[path = \"subject.rs\"]\npub mod subject;\n",
            HEADER, body, factory
        ),
        std::iter::once(subject_node.as_str()),
    );
    if lib.len() > MAX_GENERATED_SOURCE_BYTES {
        return Err(OracleGenerationError::SourceTooLarge {
            bytes: lib.len(),
            limit: MAX_GENERATED_SOURCE_BYTES,
            setting: "cg.function.source_bytes",
        });
    }
    let subject = format!(
        "use super::*;\n#[cfg(not(kani))]\n{subject}\n\
         #[cfg(kani)]\n         pub fn apply(amount: i64, meter: &mut Meter) -> Result<Outcome<Value>, eval::BodyFailure> {{\n\
             let factory = super::kani_factory_{symbol}();\n\
             let mut body = factory.begin();\n\
             let input = Resume::Start(vec![Value::Integer(exact::Integer::from(amount))]);\n\
             let transition = body.resume(input, &mut eval::LiveContext::new(u64::from(u32::MAX)), meter)?;\n\
             let Transition::Done(evaluation) = transition else {{\n\
                 return Err(sv::catalog::InternalFault::new(\"generated_function\", \"unexpected_call_transition\").into());\n\
             }};\n\
             match evaluation.outcome {{\n\
                 eval::FamilyOutcome::Evaluated(outcome) => Ok(outcome),\n\
                 _ => Err(sv::catalog::InternalFault::new(\"generated_function\", \"unexpected_family_outcome\").into()),\n\
             }}\n\
         }}\n"
    );
    Ok(KaniFunctionHarness {
        symbol,
        artifacts: vec![
            Artifact::new(
                "Cargo.toml",
                function_oracle_crate_manifest(
                    EXACT_FUNCTION_CRATE_NAME,
                    &local_codegen_dependency_source(),
                ),
            ),
            Artifact::new("src/lib.rs", lib),
            Artifact::new("src/subject.rs", subject),
            Artifact::new(
                "src/application_support.rs",
                include_str!("application_support.rs"),
            ),
            Artifact::new("src/function-inputs.json", payload),
        ],
    })
}

/// Render the admitted AC-119 amount implication as the generated subject's Rust body.
///
/// This is deliberately the one operation shape exercised by the clause control. Every
/// identifier and operator is read from the selected function node; no source expression is
/// copied from the test fixture.
#[implements("FR-015-AC-119", "FR-015-AC-151")]
fn amount_implication_subject(
    package: &CheckedPackageV2,
    function: &CheckedNodeId,
) -> Result<String, OracleGenerationError> {
    fn integer_expression(
        term: &CheckedTerm,
        graph: &CheckedGraph<'_, CheckedTerm>,
    ) -> Result<String, OracleGenerationError> {
        match term {
            CheckedTerm::Literal {
                value_kind: LiteralKind::Integer,
                value,
                ..
            } => {
                let Some(integer) = value.as_str().and_then(|value| value.parse::<i64>().ok())
                else {
                    return Err(unsupported(KaniUnsupportedReason::BodyShape));
                };
                Ok(format!("{integer}_i64"))
            }
            CheckedTerm::Reference { target } => {
                let Some(node) = graph.node(target) else {
                    return Err(unsupported(KaniUnsupportedReason::BodyShape));
                };
                if node.node_tag.as_ref() == "value" && node.semantic_form.as_ref() == "parameter" {
                    let Some(CheckedTerm::Literal {
                        value_kind: LiteralKind::Text,
                        value,
                        ..
                    }) = binding_value(&node.body, "name")
                    else {
                        return Err(unsupported(KaniUnsupportedReason::BodyShape));
                    };
                    if value.as_str() == Some("amount") {
                        Ok("amount".to_owned())
                    } else {
                        Err(unsupported(KaniUnsupportedReason::BodyShape))
                    }
                } else {
                    integer_expression(
                        graph
                            .term(target)
                            .ok_or(unsupported(KaniUnsupportedReason::BodyShape))?,
                        graph,
                    )
                }
            }
            CheckedTerm::Application { arguments, .. }
                if application_identity(term) == Some("filament.op.integer.add")
                    && arguments.len() == 2 =>
            {
                Ok(format!(
                    "({} + {})",
                    integer_expression(&arguments[0], graph)?,
                    integer_expression(&arguments[1], graph)?
                ))
            }
            _ => Err(unsupported(KaniUnsupportedReason::BodyShape)),
        }
    }

    fn boolean_expression(
        term: &CheckedTerm,
        graph: &CheckedGraph<'_, CheckedTerm>,
    ) -> Result<String, OracleGenerationError> {
        let term = match term {
            CheckedTerm::Reference { target } => graph
                .term(target)
                .ok_or(unsupported(KaniUnsupportedReason::BodyShape))?,
            term => term,
        };
        let CheckedTerm::Application { arguments, .. } = term else {
            return Err(unsupported(KaniUnsupportedReason::BodyShape));
        };
        let identity =
            application_identity(term).ok_or(unsupported(KaniUnsupportedReason::BodyShape))?;
        if identity == "filament.op.boolean.implies" && arguments.len() == 2 {
            return Ok(format!(
                "filament_contract_runtime::operators::implies_short_circuit({}, || {})",
                boolean_expression(&arguments[0], graph)?,
                boolean_expression(&arguments[1], graph)?
            ));
        }
        let operator = match identity {
            "filament.op.integer.lt" => "<",
            "filament.op.integer.le" => "<=",
            _ => return Err(unsupported(KaniUnsupportedReason::BodyShape)),
        };
        if arguments.len() != 2 {
            return Err(unsupported(KaniUnsupportedReason::BodyShape));
        }
        Ok(format!(
            "({} {operator} {})",
            integer_expression(&arguments[0], graph)?,
            integer_expression(&arguments[1], graph)?
        ))
    }

    let graph: CheckedGraph<'_, CheckedTerm> = CheckedGraph::from_checked(package);
    let body = graph
        .term(function)
        .and_then(|term| binding_value(term, "body"))
        .and_then(|term| reference_in_graph(term, &graph))
        .and_then(|body| graph.term(body))
        .ok_or(unsupported(KaniUnsupportedReason::BodyShape))?;
    let expression = boolean_expression(body, &graph)?;
    if expression
        != "filament_contract_runtime::operators::implies_short_circuit((amount < 1000_i64), || ((amount + 1_i64) <= 1000_i64))"
    {
        return Err(unsupported(KaniUnsupportedReason::BodyShape));
    }
    Ok(format!(
        "pub fn check(amount: i64) -> bool {{ {expression} }}"
    ))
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
    result: CheckedPackageV2ReadResult,
) -> Result<Box<CheckedPackageV2>, OracleGenerationError> {
    match result {
        CheckedPackageV2ReadResult::Admitted(package) => Ok(package),
        CheckedPackageV2ReadResult::Refused(refusal) => {
            Err(OracleGenerationError::KaniReaderRefused(Box::new(refusal)))
        }
        CheckedPackageV2ReadResult::Incomplete(incomplete) => Err(
            OracleGenerationError::KaniReaderIncomplete(Box::new(incomplete)),
        ),
        CheckedPackageV2ReadResult::CatalogUnavailable(error) => Err(
            OracleGenerationError::KaniReaderCatalogUnavailable(Box::new(error)),
        ),
        CheckedPackageV2ReadResult::HostAllocationFailed(error) => Err(
            OracleGenerationError::KaniReaderHostAllocationFailed(Box::new(error)),
        ),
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
#[implements("FR-021-AC-45", "FR-021-AC-46", "FR-015-AC-119", "FR-015-AC-151")]
pub fn generate_kani_function_harness(
    request: &KaniFunctionRequest,
) -> Result<KaniFunctionHarness, OracleGenerationError> {
    let payload = host_payload(request)?;
    let input_refusal = |cause| OracleGenerationError::KaniInputRefused(Box::new(cause));
    let package = admitted_package(request.read().map_err(input_refusal)?)?;
    let package: &CheckedPackageV2 = &package;
    let owner_path = |error: super::owner_path::CheckedFunctionError| {
        OracleGenerationError::KaniOwnerPathRefused { code: error.code() }
    };
    let acquired = request
        .source
        .with_checked(request.source.body_resources.rebuild(), |source| {
            acquire_checked_source(package, &source).map_err(owner_path)
        })
        .map_err(input_refusal)??;
    if let Some(operation_identity) = operation_body_function(package, &request.function)? {
        let acquired_package = admitted_package(
            request
                .read_bytes(acquired.package().package().bytes())
                .map_err(input_refusal)?,
        )?;
        let acquired_operation_identity =
            operation_body_function(&acquired_package, &request.function)?;
        let admitted_subject = amount_implication_subject(package, &request.function)?;
        let acquired_subject = amount_implication_subject(&acquired_package, &request.function)?;
        if package.name() != acquired_package.name()
            || acquired_operation_identity.as_ref() != Some(&operation_identity)
            || admitted_subject != acquired_subject
        {
            return Err(OracleGenerationError::KaniOwnerPathRefused {
                code: super::owner_path::CheckedFunctionErrorCode::OwnerIdentityMismatch,
            });
        }
        return operation_subject_harness(request, package, &operation_identity.0, payload);
    }
    let selection = select_checked_callable(package, package, &request.function, &acquired)
        .map_err(owner_path)?;
    let body = classify_selected_body(package, &request.function)?;
    if matches!(body, SelectedBody::AmountImplication)
        && !is_amount_implication_signature(&selection)
    {
        return Err(unsupported(KaniUnsupportedReason::BodyShape));
    }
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
    let owner =
        checked_function_declarations(package, &acquired, &selection).map_err(owner_path)?;
    checked_composite_declarations(&owner).map_err(owner_path)?;

    let graph = Graph::from_checked(package);
    let name = graph
        .node(&request.function)
        .and_then(|node| node.declaration.as_ref())
        .and_then(|declaration| single_segment_name(&declaration.qualified_name))
        .ok_or(unsupported(KaniUnsupportedReason::QualifiedName))?;
    let index = body_index(&source_body_indices(package), &request.function)?;
    let json_name =
        serde_json::to_string(&name).map_err(|_| OracleGenerationError::InvalidPlanState)?;
    let origin = format!(
        "sv::location::ExpressionOwner::Body {{ function: {json_name}.to_owned(), index: {index} }}"
    );
    let symbol = bounded_readable_component(&name);

    let subject_source = if matches!(body, SelectedBody::AmountImplication) {
        Some(amount_implication_subject(package, &request.function)?)
    } else {
        None
    };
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
        SelectedBody::AmountImplication => {
            owner_render::amount_implication_item(&symbol, &request.function, &origin)?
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
#[cfg(any(kani, test))]
fn descriptor_resources() -> CheckedFunctionResources {{
    CheckedFunctionResources {{
        environment_limits: sv::declaration::TypeEnvironmentLimits {{ ancestor_steps: {ancestor_steps}, work_units: {work_units} }},
        cancel: {cancel},
    }}
}}

#[cfg(any(kani, test))]
fn descriptor_prepared(resources: &CheckedFunctionResources) -> PreparedFunction {{
    PreparedFunction::from_descriptors(
        vec![{declarations}],
        vec![{parameters}],
        {result},
        sv::location::ExpressionLocation::root({origin}),
        resources.environment_limits,
        resources.cancel.clone(),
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
        work_units = resources.work_units,
        cancel = cancel_source(resources.cancelled),
    );

    let subject_node = crate::core::provenance::node_subject(&request.function);
    let lib = crate::core::provenance::with_rust_header(
        format!(
            "{HEADER}{item}{factory}{}",
            if subject_source.is_some() {
                "\n#[path = \"subject.rs\"]\npub mod subject;\n"
            } else {
                ""
            }
        ),
        std::iter::once(subject_node.as_str()),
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
                function_oracle_crate_manifest(
                    EXACT_FUNCTION_CRATE_NAME,
                    &local_codegen_dependency_source(),
                ),
            ),
            Artifact::new("src/lib.rs", lib),
            subject_source
                .map(|source| Artifact::new("src/subject.rs", source))
                .unwrap_or_else(|| {
                    Artifact::new("src/subject.rs", "// No checked subject was selected.\n")
                }),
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
) -> Option<filament_semantic_value::location::ExpressionLocation> {
    use filament_semantic_value::location::{ExpressionLocation, ExpressionOwner};
    let graph = Graph::from_checked(package);
    let declaration = graph.node(function)?.declaration.as_ref()?;
    let function_name = single_segment_name(&declaration.qualified_name)?;
    let index = source_body_indices(package).get(function).copied()?;
    Some(ExpressionLocation::root(ExpressionOwner::Body {
        function: function_name,
        index,
    }))
}

#[cfg(test)]
mod tests;
