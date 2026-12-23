//! Execute the same emitted guards with genuine checked-owner inputs.
use filament_contract_model::{
    CheckedPackageEvidence, CheckedPackageReadLimits, CheckedPackageV2, CheckedPackageV2ReadResult,
};
use filament_eval::{FamilyOutcome, StorageLimits};
use filament_exact::{
    Bounds, Cancel, CancelCause, CheckedInvariantCause, FieldValue, Integer, Outcome, PhysicalStop,
    Refusal, Stop, StorageBudget, StorageClass, Value, ValueType,
};
use filament_exact_function_oracles::application_support::{
    checked_function_declarations, select_checked_callable, CheckedFunctionResources,
    CheckedFunctionSource,
};
use filament_semantic_value::{
    declaration::{DeclarationCause, EnvironmentError, EnvironmentFailure, TypeEnvironmentLimits},
    location::{ExpressionLocation as Location, ExpressionOwner as Origin},
    object_closure::ObjectClosure,
};
use fsl_eval::context::{EvalContext, StorageSettings};
use fsl_foundation::exec::{Exec as RouteExec, StorageOwner};
use fsl_foundation::setting::default_value_limits;
use fsl_replay::{
    acquire_checked_closure, CompileUnit, DependencyInput, ModelPackageInput, ReplayLimits,
    SourceIdentity, StageLimits,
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
mod constructor_storage {
    include!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/constructor_storage.rs"
    ));
}
mod constructor_cancel {
    include!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/constructor_cancel.rs"
    ));
}
mod membership_no_storage {
    include!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/membership_no_storage.rs"
    ));
}
include!(concat!(env!("CARGO_MANIFEST_DIR"), "/fixture.rs"));

fn identity() -> SourceIdentity {
    SourceIdentity::new("agent-ix", "ir595-agreement")
}
fn acquired() -> fsl_replay::CheckedClosureCompilation {
    let (bounds, storage) = owners();
    let exec = RouteExec::route_root(&bounds, StorageOwner::new(storage, "test.checked_closure"));
    acquire_checked_closure(
        CompileUnit {
            source: identity(),
            package_name: "ir595-agreement".into(),
            path: "ir595-agreement.native",
            bytes: SOURCE.as_bytes(),
        },
        &ModelPackageInput::new(),
        &DependencyInput::default(),
        StageLimits::default(),
        ReplayLimits::default(),
        &exec,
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
    select_checked_callable(package, package, function, acquired, &bounds, &storage)
        .expect("same acquisition and owner")
}
fn resources() -> CheckedFunctionResources {
    let (bounds, storage) = owners();
    CheckedFunctionResources {
        environment_limits: TypeEnvironmentLimits::default(),
        bounds,
        storage,
    }
}
fn source(dependencies: &DependencyInput) -> CheckedFunctionSource<'_> {
    CheckedFunctionSource {
        source: identity(),
        path: "ir595-agreement.native",
        bytes: SOURCE.as_bytes(),
        packages: &[],
        dependencies,
        limits: StageLimits::default(),
        replay_limits: ReplayLimits::default(),
        body_resources: resources(),
    }
}
fn string_value(text: &str) -> Value {
    let (bounds, storage) = owners();
    Value::string(text, &bounds, &storage).unwrap()
}

fn nominal_value() -> Value {
    let package = package();
    let acquired = acquired();
    let selected = selection(&acquired, &package, "eq");
    let (bounds, storage) = owners();
    let views =
        checked_function_declarations(&package, &acquired, &selected, &bounds, &storage).unwrap();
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
    let types = healthy::inspect_environment(&package, &acquired, &selected, &resources())
        .expect("owner declarations construct successfully");
    assert_eq!(types.composites().count(), 3);
    let sv_shape = types
        .composite(named("Holder").key(), &bounds, &storage)
        .expect("Holder lookup within bounds")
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
            &bounds,
            &storage,
        )
        .unwrap();
    let choice = named("Choice");
    let fsl_replay::NominalDeclarationMember::UnionMember { variant, .. } = &choice.members()[0]
    else {
        panic!("actual Empty union member");
    };
    let empty = types
        .union(
            choice.key().clone(),
            variant.clone(),
            vec![],
            &bounds,
            &storage,
        )
        .unwrap();
    types
        .record(
            named("Holder").key().clone(),
            vec![
                ("pair", FieldValue::Present(pair)),
                ("shape", FieldValue::Present(empty)),
            ],
            &bounds,
            &storage,
        )
        .unwrap()
}
fn objects() -> ObjectClosure {
    ObjectClosure::default()
}
fn owners() -> (Bounds, StorageBudget) {
    (
        Bounds::new(default_value_limits(), Cancel::new()),
        StorageBudget::new(StorageClass::Workspace, 1 << 28),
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
            source(&dependencies),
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
            source(&dependencies),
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
            source(&dependencies),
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
        FamilyOutcome::Evaluated(Outcome::Stopped(filament_exact::Stop::Semantic(
            filament_exact::SemanticStop::Undefined(filament_exact::Undefined::DivisionByZero)
        )))
    ));
    assert_eq!(stopped.location, result_location);
    let stopped = with_context(|context| {
        refused::oracle_bool_eq(
            source(&dependencies),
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
    let error =
        duplicate::inspect_environment(&package, &acquired, &selected, &resources()).unwrap_err();
    let EnvironmentError::Failure(EnvironmentFailure::Refused(invalid)) = error else {
        panic!("genuine constructor refusal");
    };
    assert_eq!(invalid.cause, DeclarationCause::DuplicateKey);
    let (bounds, storage) = owners();
    let originals =
        checked_function_declarations(&package, &acquired, &selected, &bounds, &storage).unwrap();
    let original_name = originals[0]
        .qualified_name()
        .iter()
        .map(filament_exact::Identifier::as_str)
        .collect::<Vec<_>>()
        .join(".");
    assert_eq!(invalid.declaration, original_name);
    let dependencies = DependencyInput::default();
    let rejection = with_context(|context| {
        duplicate::oracle_eq(
            source(&dependencies),
            &package,
            &package,
            vec![nominal_value(), nominal_value()],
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
            source(&dependencies),
            &package,
            &package,
            vec![nominal_value(), nominal_value()],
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

#[trace("TC-057", "FR-042-AC-3", "FR-021-AC-39")]
#[test]
fn constructor_resource_stops_never_become_declaration_rejections() {
    let package = package();
    let dependencies = DependencyInput::default();
    let result_location = Some(Location::root(Origin::Body {
        function: "eq".into(),
        index: 0,
    }));
    let denied = with_context(|context| {
        constructor_storage::oracle_eq(
            source(&dependencies),
            &package,
            &package,
            vec![nominal_value(), nominal_value()],
            objects(),
            context.exec_mut(),
        )
    })
    .unwrap()
    .unwrap();
    assert!(
        matches!(
            &denied.outcome,
            FamilyOutcome::Evaluated(Outcome::Stopped(Stop::Physical(
                PhysicalStop::WorkspaceLimit {
                    class: StorageClass::Workspace,
                    bound: 0,
                    ..
                }
            )))
        ),
        "actual constructor reservation: {:?}",
        denied.outcome
    );
    assert_eq!(denied.location, result_location);
    let cancelled = with_context(|context| {
        constructor_cancel::oracle_eq(
            source(&dependencies),
            &package,
            &package,
            vec![nominal_value(), nominal_value()],
            objects(),
            context.exec_mut(),
        )
    })
    .unwrap()
    .unwrap();
    assert!(
        matches!(
            &cancelled.outcome,
            FamilyOutcome::Evaluated(Outcome::Stopped(Stop::Cancelled {
                cause: CancelCause::Requested
            }))
        ),
        "constructor observed cancellation: {:?}",
        cancelled.outcome
    );
    assert_eq!(cancelled.location, result_location);
}

#[trace("TC-057", "FR-042-AC-2", "FR-021-AC-40")]
#[test]
fn primitive_membership_storage_denial_stays_a_typed_stop() {
    let package = package();
    let dependencies = DependencyInput::default();
    // The test copy gives the shipped membership walk a zero-byte storage
    // owner, which denies the walk's own reservation.
    let boolean = with_context(|context| {
        membership_no_storage::oracle_bool_eq(
            source(&dependencies),
            &package,
            &package,
            vec![Value::Boolean(true), Value::Boolean(true)],
            objects(),
            context.exec_mut(),
        )
    })
    .unwrap()
    .unwrap();
    assert!(
        matches!(
            &boolean.outcome,
            FamilyOutcome::Evaluated(Outcome::Stopped(Stop::Physical(
                PhysicalStop::WorkspaceLimit {
                    class: StorageClass::Builder,
                    bound: 0,
                    ..
                }
            )))
        ),
        "Boolean membership reservation: {:?}",
        boolean.outcome
    );
    assert_eq!(
        boolean.location,
        Some(Location::root(Origin::Body {
            function: "bool_eq".into(),
            index: 1
        }))
    );
    let integer = with_context(|context| {
        membership_no_storage::oracle_add(
            source(&dependencies),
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
    .unwrap();
    assert!(
        matches!(
            &integer.outcome,
            FamilyOutcome::Evaluated(Outcome::Stopped(Stop::Physical(
                PhysicalStop::WorkspaceLimit {
                    class: StorageClass::Builder,
                    bound: 0,
                    ..
                }
            )))
        ),
        "Integer membership reservation: {:?}",
        integer.outcome
    );
}

#[trace("TC-057", "FR-042-AC-1")]
#[test]
fn native_argument_shape_guard_uses_its_exact_cause_without_a_body_charge() {
    let package = package();
    let acquired = acquired();
    let selected = selection(&acquired, &package, "bool_eq");
    let mut live = filament_eval::LiveContext::new(u64::from(u32::MAX));
    let filament_eval::Transition::Done(rejected) = with_context(|context| {
        healthy::invoke_native_body(
            &package,
            &acquired,
            &selected,
            &resources(),
            vec![],
            &mut live,
            context.exec_mut(),
        )
    })
    .unwrap() else {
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
    let filament_eval::Transition::Done(rejected) = with_context(|context| {
        healthy::invoke_native_body(
            &package,
            &acquired,
            &selected,
            &resources(),
            vec![string_value("wrong kind"), Value::Boolean(true)],
            &mut live,
            context.exec_mut(),
        )
    })
    .unwrap() else {
        panic!("terminal body guard");
    };
    invariant(
        &rejected,
        CheckedInvariantCause::GeneratedOperandKindUnsupported,
    );
}
