//! Executed imported-owner FR-021 parity through the FR-485 facade.

use ix_trace_rs::trace;

mod generated {
    pub use filament_exact_function_imported_oracles::*;
    include!(concat!(env!("CARGO_MANIFEST_DIR"), "/names.rs"));
}

use filament_contract_model::{
    CheckedNodeId, CheckedPackageEvidence, CheckedPackageReadLimits, CheckedPackageV2,
    CheckedPackageV2ReadResult,
};
use filament_eval::{FamilyOutcome, StorageLimits};
use filament_exact::{Bounds, Cancel, Integer, Outcome, StorageBudget, StorageClass, Value};
use filament_semantic_value::{declaration::TypeEnvironmentLimits, object_closure::ObjectClosure};
use fsl_eval::context::{EvalContext, ROUTE_STORAGE_SETTINGS};
use fsl_foundation::exec::{Exec as RouteExec, StorageOwner};
use fsl_foundation::setting::default_value_limits;
use fsl_replay::{
    acquire_checked_closure, ApplicationEnvironment, CompileUnit, DependencyInput, LibraryName,
    ModelPackageInput, ReplayLimits, SourceIdentity, StageLimits, SuppliedLibrary,
};
use generated::application_support::{
    checked_function_key, CheckedFunctionResources, CheckedFunctionSource,
};
use std::sync::Arc;

fn library_identity() -> SourceIdentity {
    SourceIdentity::new("agent-ix", "function-library")
}

fn importer_identity() -> SourceIdentity {
    SourceIdentity::new("agent-ix", "function-importer")
}

fn owners() -> (Bounds, StorageBudget) {
    (
        Bounds::new(default_value_limits(), Cancel::new()),
        StorageBudget::new(StorageClass::Workspace, 1 << 28),
    )
}

fn acquire(
    unit: CompileUnit<'_>,
    dependencies: &DependencyInput,
) -> fsl_replay::CheckedClosureCompilation {
    let (bounds, storage) = owners();
    let exec = RouteExec::route_root(&bounds, StorageOwner::new(storage, "test.checked_closure"));
    acquire_checked_closure(
        unit,
        &ModelPackageInput::new(),
        dependencies,
        StageLimits::default(),
        ReplayLimits::default(),
        &exec,
    )
    .expect("FSL admits the source")
}

fn with_context<R>(operation: impl FnOnce(&mut EvalContext<'_>) -> R) -> R {
    let (bounds, _) = owners();
    let mut context =
        EvalContext::route_root(&bounds, StorageLimits::default(), ROUTE_STORAGE_SETTINGS);
    operation(&mut context)
}

fn arguments() -> Vec<Value> {
    vec![
        Value::Integer(Integer::from(3_u64)),
        Value::Integer(Integer::from(4_u64)),
    ]
}

fn admitted(bytes: &[u8], library: Option<&CheckedPackageV2>) -> CheckedPackageV2 {
    let mut evidence = CheckedPackageEvidence::new();
    evidence.support_feature("filament.value.complete/v1");
    if let Some(library) = library {
        evidence
            .insert_dependency_package("test/function-library", Arc::new(library.clone()))
            .expect("one locked library owner");
    }
    let read = CheckedPackageV2::read(bytes, CheckedPackageReadLimits::bounded(), &evidence);
    let CheckedPackageV2ReadResult::Admitted(package) = read else {
        panic!("IR admits exact FSL bytes: {read:?}");
    };
    *package
}

fn function_id(package: &CheckedPackageV2) -> CheckedNodeId {
    package
        .resolved_graph()
        .nodes
        .iter()
        .find(|node| {
            node.declaration.as_ref().is_some_and(|declaration| {
                declaration.qualified_name == [Box::<str>::from("imported")]
            })
        })
        .expect("library declares imported")
        .node_id
        .clone()
}

#[trace(
    "TC-031",
    "FR-021-AC-2",
    "FR-021-AC-32",
    "FR-021-AC-35",
    "FR-021-AC-36"
)]
#[test]
fn generated_library_body_matches_importer_facade_application() {
    let compiled_library = acquire(
        CompileUnit {
            source: library_identity(),
            package_name: "test/function-library".to_owned(),
            path: "function-library.native",
            bytes: generated::LIBRARY_SOURCE.as_bytes(),
        },
        &DependencyInput::default(),
    );
    let library = admitted(compiled_library.package().package().bytes(), None);
    let dependencies = DependencyInput::new([SuppliedLibrary {
        identity: "test/function-library".to_owned(),
        source: library_identity(),
        path: "function-library.native".to_owned(),
        bytes: generated::LIBRARY_SOURCE.as_bytes().to_vec(),
    }])
    .expect("one genuine FSL library dependency");
    let importer = || CompileUnit {
        source: importer_identity(),
        package_name: "function-importer".to_owned(),
        path: "function-importer.native",
        bytes: generated::IMPORTER_SOURCE.as_bytes(),
    };
    let compiled_unit = acquire(importer(), &dependencies);
    let unit = admitted(compiled_unit.package().package().bytes(), Some(&library));
    let (bounds, storage) = owners();
    let source = CheckedFunctionSource {
        source: importer_identity(),
        path: "function-importer.native",
        bytes: generated::IMPORTER_SOURCE.as_bytes(),
        packages: &[],
        dependencies: &dependencies,
        limits: StageLimits::default(),
        replay_limits: ReplayLimits::default(),
        body_resources: CheckedFunctionResources {
            environment_limits: TypeEnvironmentLimits::default(),
            bounds,
            storage,
        },
    };
    let actual = with_context(|context| {
        generated::oracle_imported(
            source,
            &unit,
            &library,
            &library,
            arguments(),
            ObjectClosure::default(),
            context.exec_mut(),
        )
        .expect("FSL selects and accepts generated imported body")
        .expect("generated imported body completes")
    });

    let fresh = acquire(importer(), &dependencies);
    let handle = fresh.handle();
    let owner = LibraryName::new(library.name().to_owned()).expect("exact library owner id");
    let expected = with_context(|context| {
        let wire = checked_function_key(
            &library,
            &function_id(&library),
            context.bounds(),
            context.builder(),
        )
        .expect("exact function wire id");
        let selection = handle
            .lookup_callable(&owner, &wire, context.bounds(), context.builder())
            .expect("FSL selects imported callable");
        assert_eq!(selection.owner_package_name(), &owner);
        let mut registry = handle.registry();
        let environment = ApplicationEnvironment::new(ObjectClosure::default());
        registry
            .begin_call_default(&selection, arguments(), &environment, context.exec_mut())
            .expect("FSL begins without generated registration")
            .run()
            .expect("FSL interpreter completes")
    });
    assert_eq!(
        format!("{:?}", actual.outcome),
        format!("{:?}", expected.outcome)
    );
    assert!(matches!(
        actual.outcome,
        FamilyOutcome::Evaluated(Outcome::Completed(_))
    ));
    assert_eq!(actual.location, expected.location);
    assert_eq!(actual.losses, expected.losses);
}
