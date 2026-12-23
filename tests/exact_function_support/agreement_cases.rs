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
use filament_eval::{FamilyOutcome, StorageLimits};
use filament_exact::{
    Bounds, Cancel, Integer, Outcome, StorageBudget, StorageClass, Value, ValueLimits,
};
use filament_semantic_value::{declaration::TypeEnvironmentLimits, object_closure::ObjectClosure};
use fsl_eval::context::{EvalContext, ROUTE_STORAGE_SETTINGS};
use fsl_foundation::exec::{Exec as RouteExec, StorageOwner};
use fsl_replay::{
    acquire_checked_closure, ApplicationEnvironment, CompileUnit, DependencyInput, LibraryName,
    ModelPackageInput, ReplayLimits, SourceIdentity, StageLimits,
};
use generated::application_support::{
    checked_function_key, CheckedFunctionError, CheckedFunctionResources, CheckedFunctionSource,
};

fn source_identity() -> SourceIdentity {
    SourceIdentity::new("agent-ix", "ir595-agreement")
}

fn source<'a>(dependencies: &'a DependencyInput) -> CheckedFunctionSource<'a> {
    let (bounds, storage) = owners();
    CheckedFunctionSource {
        source: source_identity(),
        path: "ir595-agreement.native",
        bytes: generated::SOURCE.as_bytes(),
        packages: &[],
        dependencies,
        limits: StageLimits::default(),
        replay_limits: ReplayLimits::default(),
        body_resources: CheckedFunctionResources {
            environment_limits: TypeEnvironmentLimits::default(),
            bounds,
            storage,
        },
    }
}

fn acquire(source: &str, path: &str) -> fsl_replay::CheckedClosureCompilation {
    let (bounds, storage) = owners();
    let exec = RouteExec::route_root(&bounds, StorageOwner::new(storage, "test.checked_closure"));
    acquire_checked_closure(
        CompileUnit {
            source: source_identity(),
            package_name: "ir595-agreement".to_owned(),
            path,
            bytes: source.as_bytes(),
        },
        &ModelPackageInput::new(),
        &DependencyInput::default(),
        StageLimits::default(),
        ReplayLimits::default(),
        &exec,
    )
    .expect("FSL admits the source")
}

fn admitted(source: &str, path: &str) -> CheckedPackageV2 {
    let acquired = acquire(source, path);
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

fn package() -> CheckedPackageV2 {
    admitted(generated::SOURCE, "ir595-agreement.native")
}

fn unrelated_package() -> CheckedPackageV2 {
    const OTHER: &str = concat!(
        "language \"ix:native\" edition \"1-draft\";\n",
        "profile v = \"filament.value.complete/v1\";\n",
        "function unrelated using v(x: Int[0, 9], y: Int[0, 9]): Integer pure { x - y }\n",
    );
    admitted(OTHER, "ir595-other.native")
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

fn integers(values: &[u64]) -> Vec<Value> {
    values
        .iter()
        .map(|value| Value::Integer(Integer::from(*value)))
        .collect()
}

fn with_context<R>(operation: impl FnOnce(&mut EvalContext<'_>) -> R) -> R {
    let (bounds, _) = owners();
    let mut context =
        EvalContext::route_root(&bounds, StorageLimits::default(), ROUTE_STORAGE_SETTINGS);
    operation(&mut context)
}

fn direct(
    name: &str,
    package: &CheckedPackageV2,
    arguments: Vec<Value>,
) -> filament_eval::Evaluation {
    let acquired = acquire(generated::SOURCE, "ir595-agreement.native");
    let handle = acquired.handle();
    let owner = LibraryName::new(package.name().to_owned()).expect("admitted owner digest");
    let (bounds, storage) = owners();
    let wire = checked_function_key(package, &function(package, name), &bounds, &storage)
        .expect("admitted wire key");
    let selection = handle
        .lookup_callable(&owner, &wire, &bounds, &storage)
        .expect("FSL selects the function");
    let mut registry = handle.registry();
    let environment = ApplicationEnvironment::new(ObjectClosure::default());
    with_context(|context| {
        registry
            .begin_call_default(&selection, arguments, &environment, context.exec_mut())
            .expect("direct FSL Begin")
            .run()
            .expect("interpreted body completes")
    })
}

fn generated(
    name: &str,
    package: &CheckedPackageV2,
    arguments: Vec<Value>,
) -> filament_eval::Evaluation {
    let dependencies = DependencyInput::default();
    let source = source(&dependencies);
    let result = with_context(|context| {
        let exec = context.exec_mut();
        let objects = ObjectClosure::default();
        match name {
            "add" => generated::oracle_add(source, package, package, arguments, objects, exec),
            "multiply" => {
                generated::oracle_multiply(source, package, package, arguments, objects, exec)
            }
            "eq" => generated::oracle_eq(source, package, package, arguments, objects, exec),
            "nested" => generated::oracle_nested(
                source, package, package, package, arguments, objects, exec,
            ),
            _ => panic!("unsupported corpus function"),
        }
    });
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
        let actual = generated(name, &package, integers(&[left, right]));
        let expected = direct(name, &package, integers(&[left, right]));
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
) -> fsl_replay::ApplicationBeginRefusal {
    let acquired = acquire(generated::SOURCE, "ir595-agreement.native");
    let handle = acquired.handle();
    let owner = LibraryName::new(package.name().to_owned()).expect("admitted owner digest");
    let (bounds, storage) = owners();
    let wire = checked_function_key(package, &function(package, "add"), &bounds, &storage)
        .expect("admitted wire key");
    let selection = handle
        .lookup_callable(&owner, &wire, &bounds, &storage)
        .expect("FSL selects add");
    let mut registry = handle.registry();
    let environment = ApplicationEnvironment::new(ObjectClosure::default());
    with_context(|context| {
        match registry.begin_call_default(&selection, arguments, &environment, context.exec_mut()) {
            Ok(_) => panic!("malformed input unexpectedly began"),
            Err(refusal) => refusal,
        }
    })
}

fn refused_add(
    unit: &CheckedPackageV2,
    owner: &CheckedPackageV2,
    arguments: Vec<Value>,
) -> CheckedFunctionError {
    let dependencies = DependencyInput::default();
    with_context(|context| {
        generated::oracle_add(
            source(&dependencies),
            unit,
            owner,
            arguments,
            ObjectClosure::default(),
            context.exec_mut(),
        )
    })
    .expect_err("generated application refuses before the body runs")
}

#[trace("TC-031", "FR-021-AC-4", "FR-021-AC-5")]
#[test]
fn fsl_input_refusals_preserve_arity_precedence_over_kind() {
    let package = package();
    let inputs: [fn() -> Vec<Value>; 3] = [
        || integers(&[1]),
        || vec![Value::Boolean(true), Value::Integer(Integer::from(1_u64))],
        || vec![Value::Boolean(true)],
    ];
    for arguments in inputs {
        let actual = refused_add(&package, &package, arguments());
        let CheckedFunctionError::ApplicationBeginRefused(actual) = actual else {
            panic!("expected Begin input refusal, got {actual:?}");
        };
        let expected = direct_begin_refusal(&package, arguments());
        assert_eq!(format!("{actual:?}"), format!("{expected:?}"));
    }
}

#[trace("TC-031", "FR-021-AC-36", "FR-021-AC-37")]
#[test]
fn wrong_unit_or_owner_refuses_before_registration() {
    let admitted = package();
    let unrelated = unrelated_package();
    for (unit, owner) in [(&unrelated, &admitted), (&admitted, &unrelated)] {
        let failure = refused_add(unit, owner, integers(&[3, 4]));
        assert!(matches!(
            failure,
            CheckedFunctionError::OwnerIdentityMismatch
        ));
    }
    let healthy = generated("add", &admitted, integers(&[3, 4]));
    assert!(matches!(
        healthy.outcome,
        FamilyOutcome::Evaluated(Outcome::Completed(_))
    ));
}
