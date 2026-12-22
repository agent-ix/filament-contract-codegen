//! Executed FR-021 corpus: generated bodies and independent FR-485 session application.
//! The parent IT test writes the generated crate and the source literal used here.

use ix_trace_rs::trace;

mod generated {
    pub use filament_exact_function_oracles::*;
    include!(concat!(env!("CARGO_MANIFEST_DIR"), "/names.rs"));
}

use filament_contract_model::{
    CheckedNodeId, CheckedPackageEvidence, CheckedPackageReadLimits, CheckedPackageV2,
    CheckedPackageV2ReadResult,
};
use filament_eval::FamilyOutcome;
use filament_exact::{
    Bounds, Cancel, Integer, Outcome, StorageBudget, StorageClass, Value, ValueLimits,
};
use filament_semantic_value::object_closure::ObjectClosure;
use fsl_replay::{
    ApplicationEnvironment, CompileUnit, DependencyInput, LibraryName, ReplayLimits,
    SourceIdentity, StageLimits, acquire_checked_closure,
};
use generated::application_support::{
    CheckedFunctionError, CheckedFunctionSource, checked_function_key,
};

fn source_identity() -> SourceIdentity {
    SourceIdentity::new("agent-ix", "ir595-agreement")
}

fn source<'a>(dependencies: &'a DependencyInput) -> CheckedFunctionSource<'a> {
    CheckedFunctionSource {
        source: source_identity(),
        path: "ir595-agreement.native",
        bytes: generated::SOURCE.as_bytes(),
        packages: &[],
        dependencies,
        limits: StageLimits::default(),
        replay_limits: ReplayLimits::default(),
        body_resources: Default::default(),
    }
}

fn package() -> CheckedPackageV2 {
    let acquired = acquire_checked_closure(
        CompileUnit {
            source: source_identity(),
            package_name: "ir595-agreement".to_owned(),
            path: "ir595-agreement.native",
            bytes: generated::SOURCE.as_bytes(),
        },
        &fsl_replay::ModelPackageInput::new(),
        &DependencyInput::default(),
        StageLimits::default(),
        ReplayLimits::default(),
    )
    .expect("FSL admits the exact source used by the generator");
    let mut evidence = CheckedPackageEvidence::new();
    evidence.support_feature("filament.value.complete/v1");
    let read = CheckedPackageV2::read(
        acquired.package().package().bytes(),
        CheckedPackageReadLimits::bounded(),
        &evidence,
    );
    let CheckedPackageV2ReadResult::Admitted(package) = read else {
        panic!("Contract IR admits the same FSL bytes: {read:?}");
    };
    *package
}

fn unrelated_package() -> CheckedPackageV2 {
    const OTHER: &str = concat!(
        "language \"ix:native\" edition \"1-draft\";\n",
        "profile v = \"filament.value.complete/v1\";\n",
        "function unrelated using v(x: Int[0, 9], y: Int[0, 9]): Integer pure { x - y }\n",
    );
    let acquired = acquire_checked_closure(
        CompileUnit {
            source: source_identity(),
            package_name: "ir595-agreement".to_owned(),
            path: "ir595-other.native",
            bytes: OTHER.as_bytes(),
        },
        &fsl_replay::ModelPackageInput::new(),
        &DependencyInput::default(),
        StageLimits::default(),
        ReplayLimits::default(),
    )
    .expect("FSL admits the unrelated source");
    let mut evidence = CheckedPackageEvidence::new();
    evidence.support_feature("filament.value.complete/v1");
    let read = CheckedPackageV2::read(
        acquired.package().package().bytes(),
        CheckedPackageReadLimits::bounded(),
        &evidence,
    );
    let CheckedPackageV2ReadResult::Admitted(package) = read else {
        panic!("IR admits the unrelated FSL bytes: {read:?}");
    };
    *package
}

fn function(package: &CheckedPackageV2, name: &str) -> CheckedNodeId {
    package
        .resolved_graph()
        .nodes
        .iter()
        .find(|node| {
            node.declaration
                .as_ref()
                .is_some_and(|declaration| declaration.qualified_name == [Box::<str>::from(name)])
        })
        .unwrap_or_else(|| panic!("checked function {name}"))
        .node_id
        .clone()
}

fn owners() -> (Bounds, StorageBudget) {
    (
        Bounds::new(
            ValueLimits {
                integer_bits: u64::from(u32::MAX),
                decimal_digits: u64::from(u32::MAX),
                scale_expansion: u64::from(u32::MAX),
                text_input_bytes: u64::from(u32::MAX),
                text_scalars: u64::from(u32::MAX),
                normalized_scalars: u64::from(u32::MAX),
                unit_edges: u64::from(u32::MAX),
                value_occurrences: u64::from(u32::MAX),
            },
            Cancel::new(),
        ),
        StorageBudget::new(StorageClass::Workspace, 1 << 28),
    )
}

fn direct(
    name: &str,
    package: &CheckedPackageV2,
    arguments: Vec<Value>,
    bounds: &Bounds,
    storage: &StorageBudget,
) -> filament_eval::Evaluation {
    let acquired = acquire_checked_closure(
        CompileUnit {
            source: source_identity(),
            package_name: "ir595-agreement".to_owned(),
            path: "ir595-agreement.native",
            bytes: generated::SOURCE.as_bytes(),
        },
        &fsl_replay::ModelPackageInput::new(),
        &DependencyInput::default(),
        StageLimits::default(),
        ReplayLimits::default(),
    )
    .expect("independent FSL acquisition");
    let handle = acquired.handle();
    let owner = LibraryName::new(package.name().to_owned()).expect("admitted owner digest");
    let wire = checked_function_key(package, &function(package, name), bounds, storage)
        .expect("admitted wire key");
    let selection = handle
        .lookup_callable(&owner, &wire, bounds, storage)
        .expect("FSL selects the function");
    let mut registry = handle.registry();
    let environment = ApplicationEnvironment::new(ObjectClosure::default());
    let mut context = filament_eval::context::EvalContext::route_root(
        bounds,
        filament_eval::StorageLimits::default(),
        filament_eval::StorageSettings {
            builder: fsl_foundation::eval_storage::BUILDER_BYTES_SETTING,
            pending: fsl_foundation::eval_storage::SESSION_BYTES_SETTING,
        },
    );
    registry
        .begin_call_default(&selection, arguments, &environment, context.exec_mut())
        .expect("direct FSL Begin")
        .run()
        .expect("interpreted body completes")
}

fn generated(
    name: &str,
    package: &CheckedPackageV2,
    arguments: Vec<Value>,
) -> filament_eval::Evaluation {
    let (bounds, storage) = owners();
    let dependencies = DependencyInput::default();
    let source = source(&dependencies);
    let result = match name {
        "add" => generated::oracle_add(
            source,
            package,
            package,
            arguments,
            ObjectClosure::default(),
            &bounds,
            &storage,
        ),
        "multiply" => generated::oracle_multiply(
            source,
            package,
            package,
            arguments,
            ObjectClosure::default(),
            &bounds,
            &storage,
        ),
        "eq" => generated::oracle_eq(
            source,
            package,
            package,
            arguments,
            ObjectClosure::default(),
            &bounds,
            &storage,
        ),
        "nested" => generated::oracle_nested(
            source,
            package,
            package,
            package,
            arguments,
            ObjectClosure::default(),
            &bounds,
            &storage,
        ),
        _ => panic!("unsupported corpus function"),
    };
    result
        .expect("checked owner, lookup, registration and Begin")
        .expect("generated body completes")
}

#[trace("TC-031", "FR-014-AC-18", "FR-021-AC-2", "FR-021-AC-32")]
#[test]
fn generated_and_independent_fr485_session_match_outcomes() {
    let package = package();
    for (name, left, right) in [
        ("add", 3_u64, 4_u64),
        ("eq", 3_u64, 4_u64),
        ("nested", 3_u64, 4_u64),
        ("multiply", 4_u64, 7_u64),
    ] {
        let arguments = vec![
            Value::Integer(Integer::from(left)),
            Value::Integer(Integer::from(right)),
        ];
        let actual = generated(name, &package, arguments.clone());
        let (bounds, storage) = owners();
        let expected = direct(name, &package, arguments, &bounds, &storage);
        assert_eq!(
            format!("{:?}", actual.outcome),
            format!("{:?}", expected.outcome),
            "{name}"
        );
        assert_eq!(actual.location, expected.location, "{name} location");
        assert_eq!(actual.losses, expected.losses, "{name} losses");
        assert!(matches!(
            actual.outcome,
            FamilyOutcome::Evaluated(Outcome::Completed(_))
        ));
        if name == "multiply" {
            assert!(matches!(
                actual.outcome,
                FamilyOutcome::Evaluated(Outcome::Completed(Value::Integer(ref value)))
                    if value == &Integer::from(28_u64)
            ));
        }
    }
}

fn direct_begin_refusal(
    package: &CheckedPackageV2,
    arguments: Vec<Value>,
    bounds: &Bounds,
    storage: &StorageBudget,
) -> fsl_replay::ApplicationBeginRefusal {
    let acquired = acquire_checked_closure(
        CompileUnit {
            source: source_identity(),
            package_name: "ir595-agreement".to_owned(),
            path: "ir595-agreement.native",
            bytes: generated::SOURCE.as_bytes(),
        },
        &fsl_replay::ModelPackageInput::new(),
        &DependencyInput::default(),
        StageLimits::default(),
        ReplayLimits::default(),
    )
    .expect("independent FSL acquisition");
    let handle = acquired.handle();
    let owner = LibraryName::new(package.name().to_owned()).expect("admitted owner digest");
    let wire = checked_function_key(package, &function(package, "add"), bounds, storage)
        .expect("admitted wire key");
    let selection = handle
        .lookup_callable(&owner, &wire, bounds, storage)
        .expect("FSL selects add");
    let mut registry = handle.registry();
    let environment = ApplicationEnvironment::new(ObjectClosure::default());
    let mut context = filament_eval::context::EvalContext::route_root(
        bounds,
        filament_eval::StorageLimits::default(),
        filament_eval::StorageSettings {
            builder: fsl_foundation::eval_storage::BUILDER_BYTES_SETTING,
            pending: fsl_foundation::eval_storage::SESSION_BYTES_SETTING,
        },
    );
    match registry.begin_call_default(&selection, arguments, &environment, context.exec_mut()) {
        Ok(_) => panic!("malformed input unexpectedly began"),
        Err(refusal) => refusal,
    }
}

#[trace("TC-031", "FR-021-AC-4", "FR-021-AC-5")]
#[test]
fn fsl_input_refusals_preserve_arity_precedence_over_kind() {
    let package = package();
    for arguments in [
        vec![Value::Integer(Integer::from(1_u64))],
        vec![Value::Boolean(true), Value::Integer(Integer::from(1_u64))],
        vec![Value::Boolean(true)],
    ] {
        let dependencies = DependencyInput::default();
        let (bounds, storage) = owners();
        let actual = generated::oracle_add(
            source(&dependencies),
            &package,
            &package,
            arguments.clone(),
            ObjectClosure::default(),
            &bounds,
            &storage,
        )
        .expect_err("generated application refuses invalid input");
        let CheckedFunctionError::ApplicationBeginRefused(actual) = actual else {
            panic!("expected Begin input refusal, got {actual:?}");
        };
        let (direct_bounds, direct_storage) = owners();
        let expected = direct_begin_refusal(&package, arguments, &direct_bounds, &direct_storage);
        assert_eq!(format!("{actual:?}"), format!("{expected:?}"));
    }
}

#[trace("TC-031", "FR-021-AC-36", "FR-021-AC-37")]
#[test]
fn wrong_unit_or_owner_refuses_before_registration() {
    let admitted = package();
    let unrelated = unrelated_package();
    let arguments = vec![
        Value::Integer(Integer::from(3_u64)),
        Value::Integer(Integer::from(4_u64)),
    ];
    for (unit, owner) in [(&unrelated, &admitted), (&admitted, &unrelated)] {
        let dependencies = DependencyInput::default();
        let (bounds, storage) = owners();
        let failure = generated::oracle_add(
            source(&dependencies),
            unit,
            owner,
            arguments.clone(),
            ObjectClosure::default(),
            &bounds,
            &storage,
        )
        .expect_err("mismatched admitted identity must refuse");
        assert!(matches!(
            failure,
            CheckedFunctionError::OwnerIdentityMismatch
        ));
    }
    let healthy = generated("add", &admitted, arguments);
    assert!(matches!(
        healthy.outcome,
        FamilyOutcome::Evaluated(Outcome::Completed(_))
    ));
}
