// SPDX-License-Identifier: AGPL-3.0-or-later
//! Source rendering for concrete FR-485 function bodies.

#[cfg(test)]
use super::ExactFunctionDeclaration;
use super::{
    BinaryIntegerOperator, CheckedNodeId, ClassifiedBody, ClassifiedFunction, EqualityOperatorKind,
    ExactFunctionRefusal, FunctionNames, FunctionSourceIndex, GraphBody,
};

use crate::core::contract_package::PackageItems;
use crate::core::ir::node_key::render_checked_node_id;
use crate::oracle::claim::OracleGenerationError;

#[derive(Debug)]
pub(super) enum RenderError {
    Refusal(ExactFunctionRefusal),
    Generation(OracleGenerationError),
}
impl From<ExactFunctionRefusal> for RenderError {
    fn from(cause: ExactFunctionRefusal) -> Self {
        Self::Refusal(cause)
    }
}
impl From<OracleGenerationError> for RenderError {
    fn from(cause: OracleGenerationError) -> Self {
        Self::Generation(cause)
    }
}

/// The body forms the direct renderer can emit before nested call-site provenance lands.
#[cfg(test)]
pub(super) enum DirectBody {
    Scalar(BinaryIntegerOperator),
    Equality(EqualityOperatorKind),
}

/// Render the dormant, shape-specific Boolean body for a record or tuple.
/// Callers may use this only after the record-level Exact proof gate is open.
#[allow(
    dead_code,
    reason = "IR-264 keeps composite equality dormant until record-level Exact proof"
)]
fn composite_equality_body(
    declaration_key: &str,
    operator: EqualityOperatorKind,
    fields: &[(bool, String)],
) -> Result<String, OracleGenerationError> {
    let comparisons = fields
        .iter()
        .enumerate()
        .map(|(index, (optional, comparison))| {
            let left = format!("left_field_{index}");
            let right = format!("right_field_{index}");
            let present = format!(
                "(exact::FieldValue::Present({left}), exact::FieldValue::Present({right})) => {comparison}"
            );
            if *optional {
                format!(
                    "match (&left_slots[{index}], &right_slots[{index}]) {{ {present}, (exact::FieldValue::Absent, exact::FieldValue::Absent) | (exact::FieldValue::Null, exact::FieldValue::Null) => true, _ => false }}"
                )
            } else {
                format!(
                    "match (&left_slots[{index}], &right_slots[{index}]) {{ {present}, _ => false }}"
                )
            }
        })
        .collect::<Vec<_>>();
    let conjunction = filament_codegen_core::core::machine::composite_equality_fields(&comparisons);
    let verdict = match operator {
        EqualityOperatorKind::Equal => conjunction,
        EqualityOperatorKind::NotEqual => {
            filament_codegen_core::core::machine::expression("boolean.not", &conjunction, "")
                .ok_or(OracleGenerationError::InvalidPlanState)?
        }
    };
    Ok(format!(
        "let (Value::Composite(left), Value::Composite(right)) = (left, right) else {{ return Outcome::Stopped(exact::Stop::Semantic(exact::SemanticStop::Refused(Refusal::CheckedInvariant {{ cause: exact::CheckedInvariantCause::GeneratedOperandKindUnsupported }}))); }}; if left.declaration() != {declaration_key} || right.declaration() != {declaration_key} {{ return Outcome::Completed({}); }} let left_slots = left.slots(); let right_slots = right.slots(); if left_slots.len() != {} || right_slots.len() != {} {{ return Outcome::Stopped(exact::Stop::Semantic(exact::SemanticStop::Refused(Refusal::CheckedInvariant {{ cause: exact::CheckedInvariantCause::GeneratedArgumentShapeMismatch }}))); }} Outcome::Completed({verdict})",
        matches!(operator, EqualityOperatorKind::NotEqual),
        fields.len(),
        fields.len(),
    ))
}

/// Resolve the callable declaration in the admitted graph before rendering a direct body.
/// A body-expression ID alone is never a FSL callable key.
#[cfg(test)]
pub(super) fn checked_item<Body: GraphBody>(
    index: &FunctionSourceIndex<'_, Body>,
    symbol: &str,
    declaration: &ExactFunctionDeclaration,
    body: DirectBody,
) -> Result<String, RenderError> {
    let callable = index
        .source_function_node_id(&declaration.name, &declaration.node_id)
        .ok_or(ExactFunctionRefusal::BodyMismatch)?;
    match body {
        DirectBody::Scalar(operator) => scalar_item(
            symbol,
            callable,
            operator,
            "sv::location::ExpressionOwner::Expression",
        )
        .map_err(RenderError::Generation),
        DirectBody::Equality(operator) => equality_item(
            symbol,
            callable,
            operator,
            "sv::location::ExpressionOwner::Expression",
        )
        .map_err(RenderError::Generation),
    }
}

/// Render a survivor from its admitted callable and body identities.
pub(super) fn classified_item<Body: GraphBody>(
    index: &FunctionSourceIndex<'_, Body>,
    names: &FunctionNames<'_>,
    symbol: &str,
    function: &ClassifiedFunction<'_>,
    accounting: &PackageItems<'_>,
    result_origin: &str,
) -> Result<String, RenderError> {
    let declaration = function.declaration;
    let body = accounting
        .represented_node(&declaration.node_id)
        .ok_or(ExactFunctionRefusal::BodyMismatch)?;
    let caller = index
        .source_function_node_id(&declaration.name, body)
        .ok_or(ExactFunctionRefusal::BodyMismatch)?;
    let caller = accounting
        .original_represented_node(caller)
        .ok_or(ExactFunctionRefusal::BodyMismatch)?;
    match &function.body {
        ClassifiedBody::Scalar(operator) => {
            scalar_item(symbol, caller, *operator, result_origin).map_err(RenderError::Generation)
        }
        ClassifiedBody::Equality(operator) => {
            equality_item(symbol, caller, *operator, result_origin).map_err(RenderError::Generation)
        }
        ClassifiedBody::Call(callee) => {
            let callee_body = names.unique_node_id(callee).ok_or_else(|| {
                ExactFunctionRefusal::UnknownCallee {
                    callee: (*callee).to_owned(),
                }
            })?;
            let callee_body = accounting
                .represented_node(callee_body)
                .ok_or(ExactFunctionRefusal::BodyMismatch)?;
            let callee_function = index
                .source_function_node_id(callee, callee_body)
                .ok_or(ExactFunctionRefusal::BodyMismatch)?;
            let callee_function = accounting
                .original_represented_node(callee_function)
                .ok_or(ExactFunctionRefusal::BodyMismatch)?;
            let call = accounting
                .original_represented_node(&function.body_node_id)
                .ok_or(ExactFunctionRefusal::BodyMismatch)?;
            call_item(symbol, caller, callee_function, call, result_origin)
                .map_err(RenderError::Generation)
        }
    }
}

pub(super) const HEADER: &str = r#"// @generated by filament-contract-codegen. Do not edit.
pub mod application_support;
use application_support::{
    apply_checked_function, checked_composite_declarations, checked_function_declarations,
    select_checked_callable, selected_nested_call_site, CheckedFunctionError,
    CheckedFunctionResources, CheckedFunctionSource,
};
#[cfg_attr(kani, allow(unused_imports))]
use filament_contract_model::{CheckedNodeId, CheckedPackageV2};
use filament_eval::{self as eval, Body, BodyFactory, ChildRequest, FamilyOutcome, Resume, Transition};
use filament_exact::{self as exact, Outcome, Refusal, Value};
use filament_semantic_value::{self as sv, object_closure::ObjectClosure};

fn evaluated(outcome: Outcome<Value>, location: &sv::location::ExpressionLocation) -> eval::Evaluation {
    let location = match &outcome {
        Outcome::Completed(_) => None,
        Outcome::Stopped(_) => Some(location.clone()),
    };
    eval::Evaluation { outcome: FamilyOutcome::Evaluated(outcome), location, losses: Vec::new(), stop: None, peak_live_occurrences: 0 }
}
#[cfg(kani)]
fn rebuilt<T, E>(result: Result<T, E>) -> T {
    match result {
        Ok(value) => value,
        Err(_) => {
            kani::assert(false, "descriptor rebuild failed");
            loop {}
        }
    }
}
#[cfg(kani)]
enum ShapeDescriptor {
    Record(Vec<(&'static str, exact::ValueType, exact::Presence)>),
    Tuple(Vec<exact::ValueType>),
    Union(Vec<(&'static str, exact::NodeKey, Vec<exact::ValueType>)>),
}
#[cfg(kani)]
struct DeclarationDescriptor {
    key: exact::NodeKey,
    name: &'static str,
    node: exact::NodeKey,
    shape: ShapeDescriptor,
}
struct PreparedFunction {
    environment: sv::declaration::Admission<sv::declaration::TypeEnvironment>,
    parameters: Vec<exact::ValueType>,
    result: exact::ValueType,
    location: sv::location::ExpressionLocation,
}
impl PreparedFunction {
    #[cfg(not(kani))]
    fn new(
        declaring_package: &CheckedPackageV2,
        acquired: &fsl_replay_engine::application::CheckedClosureCompilation,
        selection: &fsl_replay_engine::application::CallableSelection,
        resources: &CheckedFunctionResources,
        location: sv::location::ExpressionLocation,
    ) -> Result<Self, CheckedFunctionError> {
        use fsl_replay_engine::application::{NominalDeclarationForm as Form, NominalDeclarationMember as Member};
        use sv::declaration::TypeEnvironment;
        let owner = checked_function_declarations(
            declaring_package,
            acquired,
            selection,
            &resources.bounds,
            &resources.storage,
        )?;
        #[allow(unused_mut)]
        let mut declarations = checked_composite_declarations(
            &owner,
            &resources.bounds,
            &resources.storage,
        )?;
        let environment = TypeEnvironment::bounded(
                declarations, [], resources.environment_limits, &resources.bounds, &resources.storage)
        .and_then(|mut environment| {
            for view in &owner {
                if view.form() == Form::Union {
                    let bindings = view.members().iter().filter_map(|member| match member {
                        Member::UnionMember { member, .. } => Some(member.clone()),
                        Member::RecordField { .. } | Member::TuplePosition { .. } => None,
                    }).collect();
                    environment.seal_union_verified(view.key().clone(), view.node().clone(), bindings, &resources.bounds, &resources.storage)?;
                }
            }
            Ok(environment)
        });
        let parameters = selection.signature().parameters().iter()
            .map(|value_type| value_type.checked_copy(&resources.bounds, &resources.storage))
            .collect::<Result<Vec<_>, _>>()
            .map_err(CheckedFunctionError::Stopped)?;
        let result = selection.signature().result()
            .checked_copy(&resources.bounds, &resources.storage)
            .map_err(CheckedFunctionError::Stopped)?;
        Ok(Self { environment, parameters, result, location })
    }
    /// Rebuild the prepared function from host-emitted literal descriptors through the
    /// genuine environment constructors. A descriptor that does not rebuild fails the proof.
    #[cfg(kani)]
    fn from_descriptors(
        declarations: Vec<DeclarationDescriptor>,
        parameters: Vec<exact::ValueType>,
        result: exact::ValueType,
        location: sv::location::ExpressionLocation,
        limits: sv::declaration::TypeEnvironmentLimits,
        bounds: &exact::Bounds,
        storage: &exact::StorageBudget,
    ) -> Self {
        use sv::declaration::{CompositeDeclaration, CompositeShape, FieldDeclaration, UnionMemberDeclaration};
        let composites = declarations.iter().map(|declaration| {
            let shape = match &declaration.shape {
                ShapeDescriptor::Record(fields) => CompositeShape::Record(fields.iter().map(|(identifier, value_type, presence)| {
                    FieldDeclaration::new(*identifier, rebuilt(value_type.checked_copy(bounds, storage)), *presence)
                }).collect()),
                ShapeDescriptor::Tuple(positions) => CompositeShape::Tuple(positions.iter().map(|value_type| rebuilt(value_type.checked_copy(bounds, storage))).collect()),
                ShapeDescriptor::Union(members) => CompositeShape::Union(members.iter().map(|(identifier, _, payload)| {
                    UnionMemberDeclaration::resolved(rebuilt(exact::Identifier::construct((*identifier).to_owned(), bounds, storage)), payload.iter().map(|value_type| rebuilt(value_type.checked_copy(bounds, storage))).collect())
                }).collect()),
            };
            CompositeDeclaration::new(declaration.key.clone(), declaration.name, shape)
        }).collect::<Vec<_>>();
        let environment = sv::declaration::TypeEnvironment::bounded(composites, [], limits, bounds, storage)
        .and_then(|mut environment| {
            for declaration in &declarations {
                if let ShapeDescriptor::Union(members) = &declaration.shape {
                    let bindings = members.iter().map(|(identifier, binding, _)| {
                        rebuilt(exact::UnionMember::construct(binding.clone(), (*identifier).to_owned(), bounds, storage))
                    }).collect();
                    environment.seal_union_verified(declaration.key.clone(), declaration.node.clone(), bindings, bounds, storage)?;
                }
            }
            Ok(environment)
        });
        Self { environment, parameters, result, location }
    }
    fn ready(&self) -> Result<Option<eval::Evaluation>, eval::BodyFailure> {
        match &self.environment {
            Ok(_) => Ok(None),
            Err(sv::declaration::EnvironmentError::Failure(sv::declaration::EnvironmentFailure::Refused(invalid))) => {
                let evaluation = eval::Evaluation {
                    outcome: FamilyOutcome::Evaluated(Outcome::Stopped(exact::Stop::Semantic(exact::SemanticStop::Refused(Refusal::CheckedInvariant {
                        cause: exact::CheckedInvariantCause::GeneratedEnvironmentRejected,
                    })))),
                    location: Some(sv::location::ExpressionLocation::root(sv::location::ExpressionOwner::TypeDeclaration { name: invalid.declaration.clone() })),
                    losses: Vec::new(),
                    stop: None,
                    peak_live_occurrences: 0,
                };
                Ok(Some(evaluation))
            }
            Err(sv::declaration::EnvironmentError::Failure(failure)) => {
                Err(eval::BodyFailure::FsvEnvironment { failure: failure.clone() })
            }
            Err(sv::declaration::EnvironmentError::Stopped(stop)) => {
                let stop = eval::settle(stop.clone())?;
                Ok(Some(evaluated(Outcome::Stopped(stop), &self.location)))
            }
        }
    }
    /// The body failure of an environment that is unavailable after `ready` has run.
    fn unavailable(error: &sv::declaration::EnvironmentError) -> eval::BodyFailure {
        match error {
            sv::declaration::EnvironmentError::Failure(failure) => {
                eval::BodyFailure::FsvEnvironment { failure: failure.clone() }
            }
            sv::declaration::EnvironmentError::Stopped(stop) => match eval::settle(stop.clone()) {
                Err(failure) => failure,
                Ok(_) => sv::catalog::InternalFault::new("generated_function", "environment_stop_unreported").into(),
            },
        }
    }
    fn finish(&self, mut evaluation: eval::Evaluation, exec: &eval::Exec<'_>) -> Result<eval::Evaluation, eval::BodyFailure> {
        let FamilyOutcome::Evaluated(Outcome::Completed(value)) = &evaluation.outcome else { return Ok(evaluation); };
        let environment = self.environment.as_ref().map_err(Self::unavailable)?;
        let admitted = match environment.admits(&self.result, value, exec.bounds(), exec.builder()) {
            Ok(admitted) => admitted,
            Err(error) => {
                evaluation.outcome = FamilyOutcome::Evaluated(Outcome::Stopped(eval::settle_environment(error)?));
                evaluation.location = Some(self.location.clone());
                return Ok(evaluation);
            }
        };
        if !admitted {
            evaluation.outcome = FamilyOutcome::Evaluated(Outcome::Stopped(exact::Stop::Semantic(exact::SemanticStop::Refused(Refusal::CheckedInvariant {
                cause: exact::CheckedInvariantCause::GeneratedUnexpectedOutcome,
            }))));
            evaluation.location = Some(self.location.clone());
        }
        Ok(evaluation)
    }
}

"#;

/// Render an own-package scalar body through the generated-body registration path.
pub(super) fn scalar_item(
    symbol: &str,
    function: &CheckedNodeId,
    operator: BinaryIntegerOperator,
    result_origin: &str,
) -> Result<String, OracleGenerationError> {
    let variant = operator.variant();
    let body = format!(
        r#"let [Value::Integer(left), Value::Integer(right)] = args.as_slice() else {{
    return Outcome::Stopped(exact::Stop::Semantic(exact::SemanticStop::Refused(Refusal::CheckedInvariant {{
        cause: exact::CheckedInvariantCause::GeneratedArgumentShapeMismatch,
    }})));
}};
match exact::evaluate_integer_arithmetic(exact::IntegerArithmetic::{variant}(left, right), None, exec.bounds(), exec.builder()) {{
    Outcome::Completed(value) => Outcome::Completed(Value::Integer(value)),
    Outcome::Stopped(stop) => Outcome::Stopped(stop),
}}"#
    );
    render_item(symbol, function, &body, result_origin)
}

/// Render an own-package Boolean or Integer equality body over the FSV leaf.
pub(super) fn equality_item(
    symbol: &str,
    function: &CheckedNodeId,
    operator: EqualityOperatorKind,
    result_origin: &str,
) -> Result<String, OracleGenerationError> {
    let variant = match operator {
        EqualityOperatorKind::Equal => "Equal",
        EqualityOperatorKind::NotEqual => "NotEqual",
    };
    let body = format!(
        r#"let [left, right] = args.as_slice() else {{
    return Outcome::Stopped(exact::Stop::Semantic(exact::SemanticStop::Refused(Refusal::CheckedInvariant {{
        cause: exact::CheckedInvariantCause::GeneratedArgumentShapeMismatch,
    }})));
}};
if !matches!(left, Value::Boolean(_) | Value::Integer(_) | Value::Composite(_) | Value::Union(_)) {{
    return Outcome::Stopped(exact::Stop::Semantic(exact::SemanticStop::Refused(Refusal::CheckedInvariant {{ cause: exact::CheckedInvariantCause::GeneratedOperandKindUnsupported }})));
}};
let [left_type, right_type] = parameters else {{
    return Outcome::Stopped(exact::Stop::Semantic(exact::SemanticStop::Refused(Refusal::CheckedInvariant {{ cause: exact::CheckedInvariantCause::GeneratedArgumentShapeMismatch }})));
}};
let checked = match environment.check_equality(
    sv::declaration::EqualityOperator::{variant},
    sv::declaration::EqualityOperand::typed(match left_type.checked_copy(exec.bounds(), exec.builder()) {{ Ok(value) => value, Err(stop) => return Outcome::Stopped(stop) }}),
    sv::declaration::EqualityOperand::typed(match right_type.checked_copy(exec.bounds(), exec.builder()) {{ Ok(value) => value, Err(stop) => return Outcome::Stopped(stop) }}),
    &sv::enumeration::EnumMemberIndex::default(), exec.bounds(), exec.builder(),
) {{
    Ok(checked) => checked,
    Err(sv::declaration::EqualityCheckError::IllTyped(error)) => return Outcome::Stopped(exact::Stop::Semantic(exact::SemanticStop::Refused(Refusal::CheckedInvariant {{
        cause: exact::CheckedInvariantCause::GeneratedEqualityCheckRejected {{ cause: error.cause }},
    }}))),
    Err(sv::declaration::EqualityCheckError::Stopped(stop)) => return Outcome::Stopped(stop),
}};
match checked.evaluate(environment, left, right, exec.bounds(), exec.builder()) {{
    Outcome::Completed(value) => Outcome::Completed(Value::Boolean(value)),
    Outcome::Stopped(stop) => Outcome::Stopped(stop),
}}"#
    );
    render_item(symbol, function, &body, result_origin)
}

fn render_item(
    symbol: &str,
    function: &CheckedNodeId,
    body: &str,
    result_origin: &str,
) -> Result<String, OracleGenerationError> {
    let function =
        render_checked_node_id(function).ok_or(OracleGenerationError::InvalidPlanState)?;
    Ok(format!(
        r#"
pub mod body_{symbol} {{
    use super::*;
    pub struct Factory(pub(super) std::sync::Arc<PreparedFunction>);
    impl BodyFactory for Factory {{
        fn begin(&self) -> Box<dyn Body> {{ Box::new(Invocation(self.0.clone())) }}
    }}
    struct Invocation(std::sync::Arc<PreparedFunction>);
    impl Body for Invocation {{
        fn resume(&mut self, input: Resume, _context: &mut eval::LiveContext, exec: &mut eval::Exec<'_>)
            -> Result<Transition, eval::BodyFailure>
        {{
            match input {{
                Resume::Start(args) => {{
                    if let Some(rejected) = self.0.ready()? {{ return Ok(Transition::Done(rejected)); }}
                    let environment = self.0.environment.as_ref().map_err(PreparedFunction::unavailable)?;
                        let outcome = match run(args, exec, &self.0.parameters, environment) {{
                            Outcome::Completed(value) => Outcome::Completed(value),
                            Outcome::Stopped(stop) => Outcome::Stopped(eval::settle(stop)?),
                        }};
                        Ok(Transition::Done(self.0.finish(evaluated(outcome, &self.0.location), exec)?))

                }},
                Resume::Again | Resume::Child(_) =>
                    Err(sv::catalog::InternalFault::new("generated_function", "unexpected_resume").into()),
            }}
        }}
    }}
    fn run(args: Vec<Value>, exec: &eval::Exec<'_>, parameters: &[exact::ValueType], environment: &sv::declaration::TypeEnvironment) -> Outcome<Value> {{
        let _ = (parameters, environment);
        {body}
    }}
}}

/// Apply this generated body to the caller's separately admitted checked unit.
#[cfg(not(kani))]
pub fn oracle_{symbol}(
    source: CheckedFunctionSource<'_>,
    admitted_unit: &CheckedPackageV2,
    declaring_package: &CheckedPackageV2,
    arguments: Vec<Value>,
    objects: ObjectClosure,
    exec: &mut eval::Exec<'_>,
) -> Result<Result<eval::Evaluation, eval::CallFailure>, CheckedFunctionError> {{
    let function = {function};
    apply_checked_function(
        source, admitted_unit, declaring_package, &function, arguments, objects, exec,
        |acquired, selection, resources| Ok(body_{symbol}::Factory(std::sync::Arc::new(PreparedFunction::new(
            declaring_package, acquired, selection, resources, sv::location::ExpressionLocation::root({result_origin}),
        )?))),
    )
}}
"#,
    ))
}

/// Render one checked nested call through the leaf scheduler. The caller and
/// callee selections and the call site all come from the same FSL acquisition.
pub(super) fn call_item(
    symbol: &str,
    caller: &CheckedNodeId,
    callee: &CheckedNodeId,
    call: &CheckedNodeId,
    result_origin: &str,
) -> Result<String, OracleGenerationError> {
    let caller = render_checked_node_id(caller).ok_or(OracleGenerationError::InvalidPlanState)?;
    let callee = render_checked_node_id(callee).ok_or(OracleGenerationError::InvalidPlanState)?;
    let call = render_checked_node_id(call).ok_or(OracleGenerationError::InvalidPlanState)?;
    Ok(format!(
        r#"
pub mod body_{symbol} {{
    use super::*;
    pub struct Factory {{
        prepared: std::sync::Arc<PreparedFunction>,
        callee: exact::NodeKey,
        site: sv::location::ExpressionLocation,
    }}
    impl Factory {{
        pub fn new(prepared: PreparedFunction, callee: exact::NodeKey, site: sv::location::ExpressionLocation) -> Self {{
            Self {{ prepared: std::sync::Arc::new(prepared), callee, site }}
        }}
    }}
    impl BodyFactory for Factory {{
        fn begin(&self) -> Box<dyn Body> {{
            Box::new(Invocation {{ prepared: self.prepared.clone(), callee: self.callee.clone(), site: self.site.clone() }})
        }}
    }}
    struct Invocation {{
        prepared: std::sync::Arc<PreparedFunction>,
        callee: exact::NodeKey,
        site: sv::location::ExpressionLocation,
    }}
    impl Body for Invocation {{
        fn resume(&mut self, input: Resume, _context: &mut eval::LiveContext, exec: &mut eval::Exec<'_>)
            -> Result<Transition, eval::BodyFailure>
        {{
            match input {{
                Resume::Start(arguments) => {{
                    if let Some(rejected) = self.prepared.ready()? {{ return Ok(Transition::Done(rejected)); }}
                    Ok(Transition::Call(ChildRequest {{
                    callee: self.callee.clone(),
                    arguments,
                    site: self.site.clone(),
                }}))
                }},
                Resume::Child(result) => Ok(Transition::Done(self.prepared.finish(*result, exec)?)),
                Resume::Again => Err(sv::catalog::InternalFault::new(
                    "generated_function", "unexpected_resume",
                ).into()),
            }}
        }}
    }}
}}

/// Apply a selected caller with one nested call through its checked site.
#[cfg(not(kani))]
pub fn oracle_{symbol}(
    source: CheckedFunctionSource<'_>,
    admitted_unit: &CheckedPackageV2,
    declaring_package: &CheckedPackageV2,
    callee_package: &CheckedPackageV2,
    arguments: Vec<Value>,
    objects: ObjectClosure,
    exec: &mut eval::Exec<'_>,
) -> Result<Result<eval::Evaluation, eval::CallFailure>, CheckedFunctionError> {{
    let caller = {caller};
    let callee = {callee};
    let call = {call};
    apply_checked_function(
        source, admitted_unit, declaring_package, &caller, arguments, objects, exec,
        |acquired, selection, resources| {{
            let callee_selection = select_checked_callable(
                admitted_unit,
                callee_package,
                &callee,
                acquired,
                &resources.bounds,
                &resources.storage,
            )?;
            let site =
                selected_nested_call_site(
                    declaring_package,
                    &call,
                    acquired,
                    selection,
                    &resources.bounds,
                    &resources.storage,
                )?;
            Ok(body_{symbol}::Factory::new(
                PreparedFunction::new(declaring_package, acquired, selection, resources, sv::location::ExpressionLocation::root({result_origin}))?,
                callee_selection.key().clone(), site.location().clone(),
            ))
        }},
    )
}}
"#,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use ix_trace_rs::trace;

    fn function() -> CheckedNodeId {
        CheckedNodeId {
            package: "function-fixture".into(),
            path: vec![filament_contract_model::CheckedNodePathSegment::Name(
                "function".into(),
            )],
            ordinal: 0,
        }
    }

    #[trace("FR-021-AC-32", "TC-031")]
    #[test]
    fn scalar_equality_and_nested_call_render_through_one_facade() {
        let source = format!(
            "{}{}{}{}",
            HEADER,
            scalar_item(
                "add",
                &function(),
                BinaryIntegerOperator::Add,
                "sv::location::ExpressionOwner::Expression"
            )
            .expect("scalar source"),
            equality_item(
                "eq",
                &function(),
                EqualityOperatorKind::Equal,
                "sv::location::ExpressionOwner::Expression"
            )
            .expect("equality source"),
            call_item(
                "nested",
                &function(),
                &function(),
                &function(),
                "sv::location::ExpressionOwner::Expression"
            )
            .expect("call source"),
        );
        syn::parse_file(&source).expect("generated direct-function source parses");
        assert_eq!(source.matches("apply_checked_function(").count(), 3);
        assert!(source.contains("exact::evaluate_integer_arithmetic"));
        assert!(source.contains("environment.check_equality"));
        assert!(source.contains("impl Body for Invocation"));
        let dense = source.split_whitespace().collect::<String>();
        assert!(dense.contains("selected_nested_call_site(declaring_package,"));
        assert!(source.contains("Transition::Call(ChildRequest"));
        assert!(!source.contains("Location::at("));
        assert!(!source.contains("filament_contract_runtime"));
        // `application_support::` is the one path that merely ends in `rt`.
        assert!(!source.replace("application_support::", "").contains("rt::"));
    }

    #[test]
    fn dormant_composite_body_preserves_identity_order_and_optional_states() {
        let source = composite_equality_body(
            "expected_key",
            EqualityOperatorKind::Equal,
            &[
                (
                    false,
                    "proved_field_zero(left_field_0, right_field_0)".to_owned(),
                ),
                (
                    true,
                    "proved_field_one(left_field_1, right_field_1)".to_owned(),
                ),
            ],
        )
        .expect("fieldwise equality source");
        assert!(source.contains("left.declaration() != expected_key"));
        assert!(source.contains("right.declaration() != expected_key"));
        assert!(source.contains("left_slots.len() != 2"));
        assert!(source.contains("left_slots[0]"));
        assert!(source.contains("left_slots[1]"));
        assert!(source.contains("FieldValue::Absent, exact::FieldValue::Absent"));
        assert!(source.contains("FieldValue::Null, exact::FieldValue::Null"));
        assert!(source.contains("proved_field_zero(left_field_0, right_field_0)"));
        assert!(source.contains("proved_field_one(left_field_1, right_field_1)"));
        assert!(source.contains("&&"));
        let not_equal = composite_equality_body(
            "expected_key",
            EqualityOperatorKind::NotEqual,
            &[(
                false,
                "proved_field_zero(left_field_0, right_field_0)".to_owned(),
            )],
        )
        .expect("fieldwise inequality source");
        assert!(not_equal.contains("Outcome::Completed((!(true && match"));
        assert!(not_equal.contains("proved_field_zero(left_field_0, right_field_0)"));
        assert!(!not_equal.contains("proved_field_zero(left_field_0, right_field_0) !="));
    }

    /// FR-021-AC-42: the Kani build drives `body_{symbol}` directly, so each
    /// body module and its factory are crate-visible and each host entry,
    /// which runs the FSL compiler, is compiled out under `cfg(kani)`.
    #[trace("FR-021-AC-42", "TC-031")]
    #[test]
    fn kani_build_keeps_body_modules_and_drops_host_entries() {
        for source in [
            scalar_item(
                "add",
                &function(),
                BinaryIntegerOperator::Add,
                "sv::location::ExpressionOwner::Expression",
            )
            .expect("scalar source"),
            equality_item(
                "eq",
                &function(),
                EqualityOperatorKind::Equal,
                "sv::location::ExpressionOwner::Expression",
            )
            .expect("equality source"),
            call_item(
                "nested",
                &function(),
                &function(),
                &function(),
                "sv::location::ExpressionOwner::Expression",
            )
            .expect("call source"),
        ] {
            assert!(source.contains("\npub mod body_"));
            assert!(source.contains("    pub struct Factory"));
            assert!(!source.contains("pub(super) struct Factory"));
            assert_eq!(
                source
                    .matches("\n#[cfg(not(kani))]\npub fn oracle_")
                    .count(),
                1
            );
            assert_eq!(source.matches("pub fn oracle_").count(), 1);
            syn::parse_file(&format!("{HEADER}{source}")).expect("generated source parses");
        }
    }
}
