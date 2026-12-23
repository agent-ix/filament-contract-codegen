//! Execute the same emitted guards with genuine checked-owner inputs.
use filament_contract_codegen::{CheckedFunctionResources, CheckedFunctionSource};
use filament_contract_model::{
    CheckedPackageEvidence, CheckedPackageReadLimits, CheckedPackageV2, CheckedPackageV2ReadResult,
};
use filament_eval::{BodyFailure, CallFailure, FamilyOutcome, StorageLimits};
use filament_exact::{
    Bounds, Cancel, CancelCause, CheckedInvariantCause, FieldValue, Integer, Outcome, Refusal,
    StorageBudget, StorageClass, Value, ValueType,
};
use filament_semantic_value::{
    declaration::{DeclarationCause, EnvironmentFailure},
    location::{ExpressionLocation as Location, ExpressionOwner as Origin},
    object_closure::ObjectClosure,
};
use fsl_eval::context::{EvalContext, StorageSettings};
use fsl_replay::{
    CompileUnit, DependencyInput, ReplayLimits, SourceIdentity, StageLimits,
    acquire_checked_closure,
};
use ix_trace_rs::trace;

mod healthy {
    include!(concat!(env!("CARGO_MANIFEST_DIR"), "/healthy.rs"));
}
mod wrong {
    include!(concat!(env!("CARGO_MANIFEST_DIR"), "/wrong.rs"));
}
mod undefined {
    include!(concat!(env!("CARGO_MANIFEST_DIR"), "/undefined.rs"));
}
mod refused {
    include!(concat!(env!("CARGO_MANIFEST_DIR"), "/refused.rs"));
}
mod duplicate {
    include!(concat!(env!("CARGO_MANIFEST_DIR"), "/duplicate.rs"));
}
mod constructor_allocation {
    include!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/constructor_allocation.rs"
    ));
}
mod constructor_capacity {
    include!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/constructor_capacity.rs"
    ));
}
mod membership_allocation {
    include!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/membership_allocation.rs"
    ));
}
mod membership_capacity {
    include!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/membership_capacity.rs"
    ));
}
include!(concat!(env!("CARGO_MANIFEST_DIR"), "/fixture.rs"));

fn identity() -> SourceIdentity {
    SourceIdentity::new("agent-ix", "ir595-agreement")
}
fn acquired() -> fsl_replay::CheckedClosureCompilation {
    acquire_checked_closure(
        CompileUnit {
            source: identity(),
            package_name: "ir595-agreement".into(),
            path: "ir595-agreement.native",
            bytes: SOURCE.as_bytes(),
        },
        [],
        &DependencyInput::default(),
        StageLimits::default(),
        ReplayLimits::default(),
    )
    .expect("real checked closure")
}
fn package() -> CheckedPackageV2 {
    let acquired = acquired();
    let mut evidence = CheckedPackageEvidence::new();
    evidence.support_feature("filament.value.complete/v1");
    match CheckedPackageV2::read(
        acquired.package().package().bytes(),
        CheckedPackageReadLimits::bounded(),
        &evidence,
    ) {
        CheckedPackageV2ReadResult::Admitted(package) => *package,
        other => panic!("IR admission: {other:?}"),
    }
}
fn selection(
    acquired: &fsl_replay::CheckedClosureCompilation,
    package: &CheckedPackageV2,
    name: &str,
) -> fsl_replay::CallableSelection {
    let function = &package
        .resolved_graph()
        .nodes
        .iter()
        .find(|node| {
            node.node_tag.as_ref() == "function"
                && node
                    .declaration
                    .as_ref()
                    .is_some_and(|d| d.qualified_name == [Box::<str>::from(name)])
        })
        .expect("actual callable")
        .node_id;
    let (bounds, storage) = owners();
    filament_contract_codegen::select_checked_callable(
        package, package, function, acquired, &bounds, &storage,
    )
    .expect("same acquisition and owner")
}
fn source(
    dependencies: &DependencyInput,
    resources: CheckedFunctionResources,
) -> CheckedFunctionSource<'_> {
    CheckedFunctionSource {
        source: identity(),
        path: "ir595-agreement.native",
        bytes: SOURCE.as_bytes(),
        packages: &[],
        dependencies,
        limits: StageLimits::default(),
        replay_limits: ReplayLimits::default(),
        body_resources: resources,
    }
}
fn nominal_value() -> Value {
    let package = package();
    let acquired = acquired();
    let selected = selection(&acquired, &package, "eq");
    let (bounds, storage) = owners();
    let views = filament_contract_codegen::checked_function_declarations(
        &package, &acquired, &selected, &bounds, &storage,
    )
    .unwrap();
    assert_eq!(
        views.len(),
        3,
        "Holder, Choice and Pair appear once despite repeated references"
    );
    let named = |name: &str| {
        views
            .iter()
            .find(|v| {
                v.qualified_name()
                    .iter()
                    .map(filament_exact::Identifier::as_str)
                    .eq([name])
            })
            .unwrap()
    };
    let types = healthy::inspect_environment(
        &package,
        &acquired,
        &selected,
        &CheckedFunctionResources::default(),
    )
    .expect("owner declarations construct successfully");
    assert_eq!(types.composites().count(), 3);
    let sv_shape = types
        .composite(named("Holder").key().clone())
        .expect("same Holder key");
    let filament_semantic_value::declaration::CompositeShape::Record(fields) = sv_shape.shape()
    else {
        panic!("checked record form");
    };
    assert_eq!(
        fields
            .iter()
            .map(|field| (field.name(), field.presence()))
            .collect::<Vec<_>>(),
        vec![
            ("pair", filament_exact::Presence::Required),
            ("shape", filament_exact::Presence::Required),
            ("flag", filament_exact::Presence::Optional)
        ],
        "native declaration assembly must preserve each actual owner presence"
    );

    let pair = types
        .tuple(
            named("Pair").key().clone(),
            vec![Value::Boolean(true), Value::Integer(Integer::from(1_i64))],
        )
        .unwrap();
    let choice = named("Choice");
    let fsl_replay::NominalDeclarationMember::UnionMember { variant, .. } = &choice.members()[0]
    else {
        panic!("actual Empty union member");
    };
    let empty = types
        .union(choice.key().clone(), variant.clone(), vec![])
        .unwrap();
    types
        .record(
            named("Holder").key().clone(),
            vec![
                ("pair", FieldValue::Present(pair)),
                ("shape", FieldValue::Present(empty)),
            ],
        )
        .unwrap()
}
fn objects() -> ObjectClosure {
    ObjectClosure::new(
        &filament_semantic_value::declaration::TypeEnvironment::default(),
        [],
        &[],
    )
    .expect("empty object closure")
}
fn owners() -> (Bounds, StorageBudget) {
    (
        Bounds::new(filament_exact::ValueLimits::default(), Cancel::new()),
        StorageBudget::new(StorageClass::Workspace, 1 << 24),
    )
}

fn with_context<R>(operation: impl FnOnce(&mut EvalContext<'_>) -> R) -> R {
    let (bounds, _) = owners();
    let mut context = EvalContext::route_root(
        &bounds,
        StorageLimits::default(),
        StorageSettings {
            builder: "test.builder_bytes",
            pending: "test.pending_bytes",
        },
    );
    operation(&mut context)
}
fn invariant(evaluation: &filament_eval::Evaluation, expected: CheckedInvariantCause) {
    assert!(
        matches!(&evaluation.outcome,
        FamilyOutcome::Evaluated(Outcome::Stopped(filament_exact::Stop::Semantic(filament_exact::SemanticStop::Refused(Refusal::CheckedInvariant { cause })))) if *cause == expected),
        "exact typed cause: {:?}",
        evaluation.outcome
    );
}

#[trace(
    "TC-057",
    "FR-042-AC-2",
    "FR-021-AC-38",
    "FR-021-AC-40",
    "FR-021-AC-43"
)]
#[test]
fn result_membership_uses_real_signature_and_preserves_stopped_arms() {
    let package = package();
    let dependencies = DependencyInput::default();
    let args = || vec![Value::Boolean(true), Value::Boolean(true)];
    let healthy = with_context(|context| {
        healthy::oracle_bool_eq(
            source(&dependencies, Default::default()),
            &package,
            &package,
            args(),
            objects(),
            context.exec_mut(),
        )
    })
    .unwrap()
    .unwrap();
    assert!(matches!(
        &healthy.outcome,
        FamilyOutcome::Evaluated(Outcome::Completed(Value::Boolean(true)))
    ));
    assert_eq!(healthy.location, None);
    let result_location = Some(Location::root(Origin::Body {
        function: "bool_eq".into(),
        index: 1,
    }));
    let mismatch = with_context(|context| {
        wrong::oracle_bool_eq(
            source(&dependencies, Default::default()),
            &package,
            &package,
            args(),
            objects(),
            context.exec_mut(),
        )
    })
    .unwrap()
    .unwrap();
    invariant(&mismatch, CheckedInvariantCause::GeneratedUnexpectedOutcome);
    assert_eq!(
        mismatch.location,
        Some(Location::root(Origin::Body {
            function: "bool_eq".into(),
            index: 1
        }))
    );
    let stopped = with_context(|context| {
        undefined::oracle_bool_eq(
            source(&dependencies, Default::default()),
            &package,
            &package,
            args(),
            objects(),
            context.exec_mut(),
        )
    })
    .unwrap()
    .unwrap();
    assert!(matches!(
        &stopped.outcome,
        FamilyOutcome::Evaluated(Outcome::Stopped(filament_exact::Stop::Semantic(filament_exact::SemanticStop::Undefined(
            filament_exact::Undefined::DivisionByZero
        ))))
    ));
    assert_eq!(stopped.location, result_location);
    let stopped = with_context(|context| {
        refused::oracle_bool_eq(
            source(&dependencies, Default::default()),
            &package,
            &package,
            args(),
            objects(),
            context.exec_mut(),
        )
    })
    .unwrap()
    .unwrap();
    invariant(
        &stopped,
        CheckedInvariantCause::GeneratedDescriptorReconstructionFailed,
    );
    assert_eq!(stopped.location, result_location);
}

#[trace("TC-057", "FR-042-AC-3", "FR-021-AC-39")]
#[test]
fn authentic_owner_declarations_construct_once_and_duplicate_keeps_original_diagnostic() {
    let package = package();
    let acquired = acquired();
    let selected = selection(&acquired, &package, "eq");
    assert_eq!(selected.signature().result(), &ValueType::Boolean);
    let error = duplicate::inspect_environment(&package, &acquired, &selected, &Default::default())
        .unwrap_err();
    let EnvironmentFailure::Refused(invalid) = error else {
        panic!("genuine constructor refusal");
    };
    assert_eq!(invalid.cause, DeclarationCause::DuplicateKey);
    let (bounds, storage) = owners();
    let originals = filament_contract_codegen::checked_function_declarations(
        &package, &acquired, &selected, &bounds, &storage,
    )
    .unwrap();
    let original_name = originals[0]
        .qualified_name()
        .iter()
        .map(filament_exact::Identifier::as_str)
        .collect::<Vec<_>>()
        .join(".");
    assert_eq!(invalid.declaration, original_name);
    let value = nominal_value();
    let dependencies = DependencyInput::default();
    let rejection = with_context(|context| {
        duplicate::oracle_eq(
            source(&dependencies, Default::default()),
            &package,
            &package,
            vec![value.clone(), value.clone()],
            objects(),
            context.exec_mut(),
        )
    })
    .unwrap()
    .unwrap();
    invariant(
        &rejection,
        CheckedInvariantCause::GeneratedEnvironmentRejected,
    );
    assert_eq!(
        rejection.location,
        Some(Location::root(Origin::TypeDeclaration {
            name: invalid.declaration
        }))
    );
    let healthy = with_context(|context| {
        healthy::oracle_eq(
            source(&dependencies, Default::default()),
            &package,
            &package,
            vec![value.clone(), value],
            objects(),
            context.exec_mut(),
        )
    })
    .unwrap()
    .unwrap();
    assert!(matches!(
        &healthy.outcome,
        FamilyOutcome::Evaluated(Outcome::Completed(Value::Boolean(true)))
    ));
}

fn environment_failure(
    result: Result<filament_eval::Evaluation, CallFailure>,
) -> (EnvironmentFailure, Option<CancelCause>) {
    let Err(CallFailure::Body(failure)) = result else {
        panic!("typed body failure: {result:?}");
    };
    let BodyFailure::FsvEnvironment {
        failure,
        cancellation,
    } = *failure
    else {
        panic!("not an internal fault");
    };
    (failure, cancellation)
}

#[trace("TC-057", "FR-042-AC-3", "FR-021-AC-39")]
#[test]
fn constructor_storage_stops_never_become_declaration_rejections() {
    let package = package();
    let dependencies = DependencyInput::default();
    let value = nominal_value();
    for capacity in [false, true] {
        let result = if capacity {
            with_context(|context| {
                constructor_capacity::oracle_eq(
                    source(&dependencies, Default::default()),
                    &package,
                    &package,
                    vec![value.clone(), value.clone()],
                    objects(),
                    context.exec_mut(),
                )
            })
            .unwrap()
        } else {
            with_context(|context| {
                constructor_allocation::oracle_eq(
                    source(&dependencies, Default::default()),
                    &package,
                    &package,
                    vec![value.clone(), value.clone()],
                    objects(),
                    context.exec_mut(),
                )
            })
            .unwrap()
        };
        let (failure, cancellation) = environment_failure(result);
        let request = match (capacity, failure) {
            (true, EnvironmentFailure::Capacity(request))
            | (false, EnvironmentFailure::Allocation(request)) => request,
            (_, other) => panic!("distinct constructor storage stop: {other:?}"),
        };
        assert!(request.amount() > 0, "actual FSV reservation request");
        assert_eq!(cancellation, None);
    }
}

#[trace("TC-057", "FR-042-AC-2", "FR-021-AC-40")]
#[test]
fn primitive_membership_has_no_storage_failure_execution_credit() {
    use std::sync::atomic::Ordering;
    let package = package();
    let dependencies = DependencyInput::default();
    for capacity in [false, true] {
        let result = if capacity {
            membership_capacity::REQUESTS.store(0, Ordering::SeqCst);
            with_context(|context| {
                membership_capacity::oracle_bool_eq(
                    source(&dependencies, Default::default()),
                    &package,
                    &package,
                    vec![Value::Boolean(true), Value::Boolean(true)],
                    objects(),
                    context.exec_mut(),
                )
            })
            .unwrap()
            .unwrap()
        } else {
            membership_allocation::REQUESTS.store(0, Ordering::SeqCst);
            with_context(|context| {
                membership_allocation::oracle_bool_eq(
                    source(&dependencies, Default::default()),
                    &package,
                    &package,
                    vec![Value::Boolean(true), Value::Boolean(true)],
                    objects(),
                    context.exec_mut(),
                )
            })
            .unwrap()
            .unwrap()
        };
        assert!(matches!(
            &result.outcome,
            FamilyOutcome::Evaluated(Outcome::Completed(Value::Boolean(true)))
        ));
        let result = if capacity {
            with_context(|context| {
                membership_capacity::oracle_add(
                    source(&dependencies, Default::default()),
                    &package,
                    &package,
                    vec![
                        Value::Integer(Integer::from(1_i64)),
                        Value::Integer(Integer::from(2_i64)),
                    ],
                    objects(),
                    context.exec_mut(),
                )
            })
            .unwrap()
            .unwrap()
        } else {
            with_context(|context| {
                membership_allocation::oracle_add(
                    source(&dependencies, Default::default()),
                    &package,
                    &package,
                    vec![
                        Value::Integer(Integer::from(1_i64)),
                        Value::Integer(Integer::from(2_i64)),
                    ],
                    objects(),
                    context.exec_mut(),
                )
            })
            .unwrap()
            .unwrap()
        };
        assert!(
            matches!(&result.outcome, FamilyOutcome::Evaluated(Outcome::Completed(Value::Integer(value))) if *value == Integer::from(3_i64))
        );
        let requests = if capacity {
            membership_capacity::REQUESTS.load(Ordering::SeqCst)
        } else {
            membership_allocation::REQUESTS.load(Ordering::SeqCst)
        };
        assert_eq!(
            requests, 0,
            "primitive membership makes no actual reservation: no storage-failure execution credit"
        );
    }
}

#[trace("TC-057", "FR-042-AC-1")]
#[test]
fn native_argument_shape_guard_uses_its_exact_cause_without_a_body_charge() {
    let package = package();
    let acquired = acquired();
    let selected = selection(&acquired, &package, "bool_eq");
    let mut live = filament_eval::LiveContext::new(u64::from(u32::MAX));
    let filament_eval::Transition::Done(rejected) =
        healthy::invoke_native_body(&package, &acquired, &selected, vec![], &mut live).unwrap()
    else {
        panic!("terminal body guard");
    };
    invariant(
        &rejected,
        CheckedInvariantCause::GeneratedArgumentShapeMismatch,
    );
}

#[trace("TC-057", "FR-042-AC-1")]
#[test]
fn native_operand_kind_guard_uses_its_exact_cause_without_a_body_charge() {
    let package = package();
    let acquired = acquired();
    let selected = selection(&acquired, &package, "bool_eq");
    let mut live = filament_eval::LiveContext::new(u64::from(u32::MAX));
    let filament_eval::Transition::Done(rejected) = healthy::invoke_native_body(
        &package,
        &acquired,
        &selected,
        vec![Value::String("wrong kind".into()), Value::Boolean(true)],
        &mut live,
    )
    .unwrap() else {
        panic!("terminal body guard");
    };
    invariant(
        &rejected,
        CheckedInvariantCause::GeneratedOperandKindUnsupported,
    );
}
