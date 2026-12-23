// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Agent-IX

//! Component execution of the production emitter, without claiming strict IR admission.

use super::{
    CompositeEqualityItem, EqualityOperandDescriptor, EqualityOperatorKind, RenderedItem,
    SourceBuilder,
};
use filament_exact as exact;
use ix_trace_rs::trace;
use std::{fs, process::Command};

const SOURCE: &str = "language \"ix:native\" edition \"1-draft\";\nprofile v = \"filament.value.complete/v1\";\nrecord Point { x: Boolean; }\nrecord OtherPoint { x: Boolean; }\nfunction subject using v(a: Boolean, b: Boolean): Boolean pure { a = b }\n";

#[trace("TC-029", "FR-018-AC-48", "FR-018-AC-49")]
#[test]
fn emitted_preparation_retains_native_errors_and_semantic_precedence() {
    let bounds = exact::Bounds::new(
        fsl_foundation::setting::default_value_limits(),
        exact::Cancel::new(),
    );
    let storage = exact::StorageBudget::new(exact::StorageClass::Workspace, 1 << 24);
    let exec = fsl_foundation::exec::Exec::route_root(
        &bounds,
        fsl_foundation::exec::StorageOwner::new(storage, "test.equality_preparation"),
    );
    let compiled = filament_codegen_core::core::fsl_replay::compile_package(
        fsl_replay_spine::spine::compile::CompileRequest::new(
            fsl_replay_spine::spine::compile::CompileUnit {
                source: fsl_foundation::SourceIdentity::new("test", "equality-preparation.native"),
                package_name: "equality-native-preparation".to_owned(),
                path: "equality-preparation.native",
                bytes: SOURCE.as_bytes(),
            },
            &fsl_model_intake::ModelPackageInput::new(),
            &fsl_replay_spine::spine::DependencyInput::default(),
            fsl_replay_base::limits::spine_limits::StageLimits::default(),
            fsl_replay_base::bounds::ReplayLimits::default(),
        ),
        &exec,
    )
    .expect("the public producer issues real component identities");
    let packet: serde_json::Value = serde_json::from_slice(compiled.package().bytes()).unwrap();
    let nodes = packet["semantic_graph"]["nodes"].as_array().unwrap();
    let node_id = serde_json::from_value(
        nodes
            .iter()
            .find(|node| node["body"]["operation"]["identity"] == "filament.op.boolean.eq")
            .unwrap()["node_id"]
            .clone(),
    )
    .unwrap();
    let boolean = serde_json::from_value(
        nodes
            .iter()
            .find(|node| node["node_tag"] == "scalar_type" && node["semantic_form"] == "boolean")
            .unwrap()["node_id"]
            .clone(),
    )
    .unwrap();
    let item = CompositeEqualityItem {
        node_id,
        operator: EqualityOperatorKind::Equal,
        left: EqualityOperandDescriptor {
            source_type: boolean,
            conversion_target: None,
        },
        right: EqualityOperandDescriptor {
            source_type: serde_json::from_value(
                nodes
                    .iter()
                    .find(|node| {
                        node["node_tag"] == "scalar_type" && node["semantic_form"] == "boolean"
                    })
                    .unwrap()["node_id"]
                    .clone(),
            )
            .unwrap(),
            conversion_target: None,
        },
    };
    let mut builder = SourceBuilder::new(super::MAX_GENERATED_SOURCE_BYTES).unwrap();
    builder.expected_package = Some("equality-native-preparation".into());
    builder.expected_package_bytes =
        Some(String::from_utf8(compiled.package().bytes().to_vec()).unwrap());
    builder
        .item(
            "component",
            &item,
            &RenderedItem {
                union_seals: String::new(),
                requires_context: false,
                composites: Vec::new(),
                left_source: "exact::ValueType::Boolean".to_owned(),
                left_target: None,
                // Arm only after descriptor reconstruction, immediately before the real owner walk.
                right_source:
                    "{ native_checks::arm_at_type_boundary(); exact::ValueType::Boolean }"
                        .to_owned(),
                right_target: None,
            },
        )
        .unwrap();
    let artifacts = builder.finish(super::MAX_GENERATED_SOURCE_BYTES).unwrap();
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
    let scratch = root.join("target/tmp/equality-native-preparation");
    fs::create_dir_all(scratch.join("src")).unwrap();
    for artifact in artifacts {
        fs::write(scratch.join(artifact.path), artifact.contents).unwrap();
    }
    let library = scratch.join("src/lib.rs");
    let emitted = fs::read_to_string(&library).unwrap();
    fs::write(&library, format!("{emitted}\n{NATIVE_CHECKS}")).unwrap();
    fs::write(scratch.join("source.native"), SOURCE).unwrap();
    fs::write(
        scratch.join("checked-package.json"),
        compiled.package().bytes(),
    )
    .unwrap();
    let manifest = format!(
        "{}\n[dev-dependencies]\nfsv-failing-allocator = {{ {} }}\nfilament-exact = {{ {}, features = [\"test-support\"] }}\nfsl-foundation = {{ {} }}\n",
        crate::core::profile::equality_oracle_crate_manifest("equality-native-preparation"),
        crate::core::profile::SEMANTIC_VALUE_DEPENDENCY_SOURCE,
        crate::core::profile::EXACT_DEPENDENCY_SOURCE,
        crate::core::profile::FSL_FOUNDATION_DEPENDENCY_SOURCE
    );
    fs::write(scratch.join("Cargo.toml"), manifest).unwrap();
    fs::copy(root.join("../../Cargo.lock"), scratch.join("Cargo.lock")).unwrap();
    // The scratch adds a dependency from a git source the lock already pins, and resolving that
    // offline would move every package of the source to the newest cached branch head. Hold each
    // such package at the revision the root lock names.
    let lock = fs::read_to_string(root.join("../../Cargo.lock")).unwrap();
    for package in ["filament-semantic-value", "filament-exact"] {
        let rev = locked_git_revision(&lock, package);
        let hold = Command::new(env!("CARGO"))
            .args(["update", "--offline", "-p", package, "--precise", &rev])
            .current_dir(&scratch)
            .output()
            .unwrap();
        assert!(
            hold.status.success(),
            "hold {package} at {rev}: {}",
            String::from_utf8_lossy(&hold.stderr)
        );
    }
    let metadata = Command::new(env!("CARGO"))
        .args(["metadata", "--offline", "--format-version", "1"])
        .current_dir(&scratch)
        .output()
        .unwrap();
    assert!(
        metadata.status.success(),
        "native metadata: {}",
        String::from_utf8_lossy(&metadata.stderr)
    );
    let run = Command::new(env!("CARGO"))
        .args(["test", "--locked", "--offline", "--lib"])
        .current_dir(&scratch)
        .output()
        .unwrap();
    assert!(
        run.status.success(),
        "emitted native preparation failed:\n{}\n{}",
        String::from_utf8_lossy(&run.stdout),
        String::from_utf8_lossy(&run.stderr)
    );
    assert!(String::from_utf8_lossy(&run.stdout)
        .contains("test native_checks::preparation_preserves_owner_errors_and_semantics ... ok"));
}

const NATIVE_CHECKS: &str = r#"
#[cfg(test)]
mod native_checks {
use super::*;
use std::cell::Cell;
use sv::TypeCheckError;
#[global_allocator]
static ALLOCATOR: fsv_failing_allocator::FailingAllocator = fsv_failing_allocator::FailingAllocator;
thread_local! { static DENY_AT_BOUNDARY: Cell<Option<usize>> = const { Cell::new(None) }; }
pub(super) fn arm_at_type_boundary() {
    if let Some(count) = DENY_AT_BOUNDARY.with(Cell::take) { fsv_failing_allocator::arm(count); }
}
fn owners() -> (exact::Bounds, exact::StorageBudget) {
    (exact::Bounds::new(exact::ValueLimits {
        integer_bits: 4096, decimal_digits: 4096, scale_expansion: 4096,
        text_input_bytes: 4096, text_scalars: 4096, normalized_scalars: 4096,
        unit_edges: 4096, value_occurrences: 4096,
    }, exact::Cancel::new()), exact::StorageBudget::new(exact::StorageClass::Retained, u64::MAX))
}
#[test]
fn preparation_preserves_owner_errors_and_semantics() {
    let compile_bounds = exact::Bounds::new(fsl_foundation::setting::default_value_limits(), exact::Cancel::new());
    let compile_storage = exact::StorageBudget::new(exact::StorageClass::Workspace, 1 << 24);
    let exec = fsl_foundation::exec::Exec::route_root(
        &compile_bounds,
        fsl_foundation::exec::StorageOwner::new(compile_storage, "test.equality_preparation"),
    );
    let compiled = fsl_replay::compile_admitted(fsl_replay::CompileRequest::new(fsl_replay::CompileUnit {
        source: fsl_replay::SourceIdentity::new("test", "equality-preparation.native"),
        package_name: "equality-native-preparation".to_owned(), path: "equality-preparation.native",
        bytes: include_bytes!("../source.native"),
    }, &fsl_replay::ModelPackageInput::new(), &fsl_replay::DependencyInput::default(), fsl_replay::StageLimits::default(), fsl_replay::ReplayLimits::default()), &exec).unwrap();
    let context = compiled.context();
    let direct_environment = sv::TypeEnvironment::default();
    let (bounds, storage) = owners();
    fsv_failing_allocator::arm(0);
    let expected = direct_environment.try_check_type(&exact::ValueType::Boolean, &bounds, &storage);
    let direct_bytes = fsv_failing_allocator::disarm();
    let Err(TypeCheckError::Stopped(expected)) = expected else { panic!("real owner type-walk denial"); };
    assert!(direct_bytes.is_some_and(|bytes| bytes > 0));
    assert!(matches!(expected, exact::Stop::Physical(exact::PhysicalStop::Allocation { .. })), "{expected:?}");
    // Both left-native and right-native denial run through the actual emitted constructor.
    for allowed in [0, 1] {
        let (bounds, storage) = owners();
        DENY_AT_BOUNDARY.with(|slot| slot.set(Some(allowed)));
        let result = environment_component(Some(context), &bounds, &storage);
        let denied = fsv_failing_allocator::disarm();
        assert_eq!(denied, direct_bytes);
        let Err(EnvironmentError::Stopped(actual)) = result else { panic!("native error must stop preparation without a capability"); };
        assert_eq!(actual, expected);
    }
    let prepared = environment_component(Some(context), &bounds, &storage).unwrap();
    let left = exact::Value::Boolean(true);
    let right = exact::Value::Boolean(false);
    let actual = oracle_component(&prepared, &left, &right, &bounds, &storage);
    let checked = direct_environment.check_equality(sv::EqualityOperator::Equal, sv::EqualityOperand::typed(exact::ValueType::Boolean), sv::EqualityOperand::typed(exact::ValueType::Boolean), &filament_semantic_value::enumeration::EnumMemberIndex::default(), &bounds, &storage).unwrap();
    assert_eq!(actual, checked.evaluate(&direct_environment, &left, &right, &bounds, &storage));
    assert_eq!(actual, exact::Outcome::Completed(false));
    let key = |name: &str| context.composites().find(|declaration| declaration.qualified_name().last().unwrap().as_str() == name).unwrap().key().clone();
    let point = key("Point");
    let other = key("OtherPoint");
    let missing = exact::ValueType::Composite(point);
    let wrong = sv::TypeEnvironment::bounded([sv::CompositeDeclaration::new(other, "OtherPoint", sv::CompositeShape::Record(vec![sv::FieldDeclaration::new("x", exact::ValueType::Boolean, exact::Presence::Required)]))], [], Default::default(), &bounds, &storage).unwrap();
    for environment in [sv::TypeEnvironment::default(), wrong] {
        let Err(TypeCheckError::Refused(expected)) = environment.try_check_type(&missing, &bounds, &storage) else { panic!("real owner missing-key cause"); };
        let mut private_fault = environment_component(Some(context), &bounds, &storage).unwrap();
        private_fault.environment = environment;
        private_fault.left_source = missing.checked_copy(&bounds, &storage).unwrap();
        private_fault.left_target = None;
        // Left consumes its root reservation and refuses. A right walk would hit this denial.
        fsv_failing_allocator::arm(1);
        let retained = comparison_type_refusal(&private_fault.environment, &private_fault.left_source, &private_fault.right_source, &bounds, &storage);
        let denied = fsv_failing_allocator::disarm();
        assert_eq!(denied, None, "left semantic refusal prevents the right native failure");
        private_fault.type_refusal = retained.unwrap();
        assert_eq!(private_fault.type_refusal, Some(expected));
        let (bounds, storage) = owners();
        fsv_failing_allocator::arm(0);
        let refused = oracle_component(&private_fault, &left, &right, &bounds, &storage);
        let repeated_walk = fsv_failing_allocator::disarm();
        assert_eq!(repeated_walk, None, "oracle consumes the retained cause without repeating type traversal");
        assert_eq!(refused, exact::Outcome::Stopped(exact::Stop::Semantic(exact::SemanticStop::Refused(exact::Refusal::CheckedInvariant { cause: exact::CheckedInvariantCause::GeneratedTypeCheckRejected { cause: expected.cause } }))));
        private_fault.binding = "different";
        assert_eq!(oracle_component(&private_fault, &left, &right, &bounds, &storage), exact::Outcome::Stopped(exact::Stop::Semantic(exact::SemanticStop::Refused(exact::Refusal::CheckedInvariant { cause: exact::CheckedInvariantCause::GeneratedDescriptorReconstructionFailed }))));
        let right_refusal = comparison_type_refusal(&private_fault.environment, &exact::ValueType::Boolean, &private_fault.left_source, &bounds, &storage).unwrap();
        assert_eq!(right_refusal, Some(expected));
    }
}
}
"#;

/// The git revision `Cargo.lock` records for `package`.
fn locked_git_revision(lock: &str, package: &str) -> String {
    let header = format!("name = \"{package}\"\n");
    let entry = lock
        .split("[[package]]")
        .find(|entry| entry.contains(&header));
    let source = entry
        .and_then(|entry| {
            entry
                .lines()
                .find(|line| line.starts_with("source = \"git+"))
        })
        .unwrap_or_else(|| panic!("{package} is a locked git package"));
    source
        .rsplit('#')
        .next()
        .unwrap()
        .trim_end_matches('"')
        .to_owned()
}
