//! FR-033-AC-18 native artifact authentication. Native Boolean execution is not
//! backend proof, shadow evidence or an invented occurrence-pair count (IR-806).
use super::{admitted_enum_equality, composite_equality_agreement, composite_original_eq};
use filament_contract_codegen::{
    CompositeBuildError, CompositeDriverObservation, CompositeEqualityOracles, LockedSource,
    OriginalCompositeArtifactBinding, OriginalCompositeEqContext, ReplayInputs,
    WitnessDecodeLimits,
};
use filament_contract_model::{
    CheckedNodeId, CheckedOccurrence, CheckedOccurrenceRole, CheckedPackageReadLimits,
    CheckedPackageV2,
};
use filament_exact::Outcome;
use fsl_replay::{EqualityOperator, ReplayLimits, WitnessValue};
use ix_trace_rs::trace;
use std::{collections::BTreeMap, fs, path::PathBuf, process::Command};

fn source() -> LockedSource {
    LockedSource {
        authority: "test".to_owned(),
        identity: "composite-agreement.native".to_owned(),
        bytes: composite_original_eq::SOURCE.as_bytes().to_vec(),
    }
}
fn limits() -> filament_exact::ValueLimits {
    filament_exact::ValueLimits {
        integer_bits: u64::MAX,
        decimal_digits: u64::MAX,
        scale_expansion: u64::MAX,
        text_input_bytes: u64::MAX,
        text_scalars: u64::MAX,
        normalized_scalars: u64::MAX,
        unit_edges: u64::MAX,
        value_occurrences: u64::MAX,
    }
}
fn context(
    package: &CheckedPackageV2,
    raw_package: fsl_replay::ReplayPackage,
    selection: &str,
) -> OriginalCompositeEqContext {
    OriginalCompositeEqContext::new(
        package.clone(),
        raw_package,
        &source(),
        ReplayInputs {
            clocks: Default::default(),
            decode_limits: WitnessDecodeLimits {
                bytes: 8 * 1024 * 1024,
                values: 2,
            },
            package_name: "composite-agreement".to_owned(),
            invocation: crate::test_invocation_ref(),
            function_observation: Some(crate::function_source_observation(
                &crate::test_invocation_ref(),
                filament_semantic_value::value_path::ObservationIdentity {
                    authority: "agent-ix".to_owned(),
                    identity: "test:pre-snapshot".to_owned(),
                },
            )),
            source: source(),
            dependencies: vec![],
            bounds: std::sync::Arc::new(filament_exact::Bounds::new(
                limits(),
                filament_exact::Cancel::new(),
            )),
            storage: std::sync::Arc::new(filament_exact::StorageBudget::new(
                filament_exact::StorageClass::Workspace,
                u64::MAX,
            )),
            stage_limits: BTreeMap::new(),
            supplied_limits: None,
            declared_domains: vec![],
            replay_limits: ReplayLimits::default(),
        },
        selection,
        CheckedPackageReadLimits::bounded(),
    )
    .unwrap()
}
pub(super) fn binding(
    package: &CheckedPackageV2,
    compiled: &fsl_replay::EmittedUnit<fsl_replay::AdmittedContext>,
    generated: &CompositeEqualityOracles,
    node: &CheckedNodeId,
    occurrence: &CheckedOccurrence,
) -> Result<OriginalCompositeArtifactBinding, CompositeBuildError> {
    context(
        package,
        fsl_replay::ReplayPackage::read(compiled.package().bytes(), u64::MAX).unwrap(),
        "f",
    )
    .retain_generated_artifact(
        generated,
        node,
        occurrence,
        EqualityOperator::Equal,
        &composite_original_eq::parameter_bounds(package, node, occurrence),
        [
            WitnessValue::Sequence(vec![WitnessValue::Integer(1), WitnessValue::Integer(2)]),
            WitnessValue::Sequence(vec![WitnessValue::Integer(1), WitnessValue::Integer(2)]),
        ],
    )
}

fn independent_body(
    package: &CheckedPackageV2,
    compiled: &fsl_replay::EmittedUnit<fsl_replay::AdmittedContext>,
    selection: &str,
) -> filament_contract_codegen::OriginalCompositeEqRequest {
    let item = admitted_enum_equality::direct_source_item(package, selection);
    let node = item.node_id.clone();
    let node_record = package
        .resolved_graph()
        .nodes
        .iter()
        .find(|entry| entry.node_id == node)
        .unwrap();
    let occurrence = node_record
        .occurrences
        .iter()
        .find(|entry| entry.role == CheckedOccurrenceRole::Expression)
        .unwrap();
    let context = context(
        package,
        fsl_replay::ReplayPackage::read(compiled.package().bytes(), u64::MAX).unwrap(),
        selection,
    );
    let bounds = composite_original_eq::parameter_bounds(package, &node, occurrence);
    let packet = context
        .parity_packet(&node, occurrence, EqualityOperator::Equal, &bounds)
        .unwrap();
    context
        .request_from_packet(packet, &node, occurrence, EqualityOperator::Equal, &bounds)
        .unwrap()
}
fn observe(
    package: &CheckedPackageV2,
    binding: &OriginalCompositeArtifactBinding,
    mutant: bool,
) -> CompositeDriverObservation {
    let target = std::env::var_os("CARGO_TARGET_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("target"));
    let scratch = super::native_driver_artifacts::Scratch::create(&target, "ir1184-composite");
    for artifact in binding.artifacts() {
        let path = scratch.0.join(&artifact.path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, &artifact.contents).unwrap();
    }
    if mutant {
        let path = scratch.0.join("src/lib.rs");
        let original = fs::read_to_string(&path).unwrap();
        let changed = original.replace(
            "sv::EqualityOperator::Equal",
            "sv::EqualityOperator::NotEqual",
        );
        assert_ne!(
            original, changed,
            "mutate the actual emitted comparison, never regenerate over it"
        );
        fs::write(path, changed).unwrap();
    }
    fs::write(scratch.0.join("original.native"), &source().bytes).unwrap();
    let program = format!(
        r#"#[path="src/lib.rs"] mod generated;
use filament_exact as exact;
use exact::{{Integer, IntegerInterval, Value, ValueType, CollectionType, CollectionKind, CardinalityBound}};
fn main() {{
 let source=include_bytes!("original.native");
 let compile_bounds=exact::Bounds::new(fsl_foundation::setting::default_value_limits(), exact::Cancel::new());
 let exec=fsl_foundation::exec::Exec::route_root(&compile_bounds, fsl_foundation::exec::StorageOwner::new(exact::StorageBudget::new(exact::StorageClass::Workspace, 1 << 28), "test.composite_binding"));
 let compiled=fsl_replay::compile_admitted(fsl_replay::CompileRequest::new(fsl_replay::CompileUnit {{ source:fsl_replay::SourceIdentity::new("test", "composite-agreement.native"),package_name:"composite-agreement".to_owned(),path:"composite-agreement.native",bytes:source }},&fsl_replay::ModelPackageInput::new(),&fsl_replay::DependencyInput::default(),fsl_replay::StageLimits::default(),fsl_replay::ReplayLimits::default()), &exec).expect("same actual original context");
 let limits=exact::{:?};
 let bounds=exact::Bounds::new(limits, exact::Cancel::new());
 let storage=exact::StorageBudget::new(exact::StorageClass::Workspace, 1 << 28);
 let environment=generated::{}(Some(compiled.context()), &bounds, &storage).expect("original generated environment");
 let ty=CollectionType::new(CollectionKind::Sequence,ValueType::Int(IntegerInterval::construct(Integer::from(0_i64),Integer::from(9_i64),&bounds,&storage).unwrap()),Some(CardinalityBound::new(0,3).unwrap()));
 let value=exact::form_collection(&ty,vec![Value::Integer(Integer::from(1_i64)),Value::Integer(Integer::from(2_i64))],&bounds,&storage).completed().unwrap();
 let outcome=generated::{}(&environment,&value,&value,&bounds,&storage);
 match outcome {{ Outcome::Completed(value)=>println!("native:{{value}}"), other=>panic!("native stopped: {{other:?}}") }}
}}"#,
        binding.value_limits(),
        binding.environment_symbol(),
        binding.oracle_symbol()
    );
    let program = program.replace(
        "match outcome { Outcome::",
        "match outcome { exact::Outcome::",
    );
    fs::write(scratch.0.join("driver.rs"), program).unwrap();
    let mut command = Command::new("timeout");
    command
        .args(["180", "rustc", "--edition=2021", "--cap-lints=allow"])
        .arg(scratch.0.join("driver.rs"))
        .arg("-o")
        .arg(scratch.0.join("driver"));
    for path in super::native_driver_artifacts::dependency_search_paths() {
        command
            .arg("-L")
            .arg(format!("dependency={}", path.display()));
    }
    for name in [
        "filament_exact",
        "filament_semantic_value",
        "filament_contract_model",
        "fsl_replay",
        "fsl_foundation",
        "filament_contract_runtime",
        "serde_json",
        "filament_canonical",
    ] {
        let library = super::native_driver_artifacts::dependency(name);
        command
            .arg("--extern")
            .arg(format!("{name}={}", library.display()));
    }
    super::native_driver_artifacts::compiler(&mut command);
    let compiled = command.output().unwrap();
    assert!(
        compiled.status.success(),
        "compile actual emitted composite bytes: {}",
        String::from_utf8_lossy(&compiled.stderr)
    );
    let executed = Command::new("timeout")
        .arg("60")
        .arg(scratch.0.join("driver"))
        .output()
        .unwrap();
    assert!(
        executed.status.success(),
        "execute actual emitted composite oracle: {}",
        String::from_utf8_lossy(&executed.stderr)
    );
    let stdout = String::from_utf8(executed.stdout).unwrap();
    let outcome = match stdout.trim() {
        "native:true" => Outcome::Completed(true),
        "native:false" => Outcome::Completed(false),
        other => panic!("actual native result {other}"),
    };
    let mut actual_source = source();
    actual_source.bytes = fs::read(scratch.0.join("original.native")).unwrap();
    CompositeDriverObservation {
        staged_entries: binding
            .artifacts()
            .iter()
            .map(|artifact| {
                (
                    artifact.path.clone(),
                    fs::read(scratch.0.join(&artifact.path)).unwrap(),
                )
            })
            .collect(),
        oracle_symbol: binding.oracle_symbol().to_owned(),
        environment_symbol: binding.environment_symbol().to_owned(),
        operands: [
            WitnessValue::Sequence(vec![WitnessValue::Integer(1), WitnessValue::Integer(2)]),
            WitnessValue::Sequence(vec![WitnessValue::Integer(1), WitnessValue::Integer(2)]),
        ],
        value_limits: binding.value_limits(),
        source: actual_source,
        package: package.clone(),
        outcome,
    }
}

#[trace("TC-048", "FR-033-AC-18")]
#[test]
fn original_composite_body_and_actual_emitted_bytes_have_independent_authority() {
    let compiled =
        composite_equality_agreement::fixture::compile_source(composite_original_eq::SOURCE);
    let package = admitted_enum_equality::checked(&compiled, &[]);
    let item = admitted_enum_equality::direct_source_item(&package, "f");
    let node = item.node_id.clone();
    let generated =
        admitted_enum_equality::generate_items(&package, Some(compiled.context()), &[item], &[])
            .unwrap();
    let node_record = package
        .resolved_graph()
        .nodes
        .iter()
        .find(|entry| entry.node_id == node)
        .unwrap();
    let mut occurrences = node_record
        .occurrences
        .iter()
        .filter(|entry| entry.role == CheckedOccurrenceRole::Expression);
    let occurrence = occurrences.next().unwrap().clone();
    assert!(occurrences.next().is_none());
    let original = binding(&package, &compiled, &generated, &node, &occurrence).unwrap();
    let observed = observe(&package, &original, false);
    assert_eq!(observed.outcome, Outcome::Completed(true));
    let original_request = independent_body(&package, &compiled, "f");
    let authenticated = original
        .complete(original_request.preimage(), observed)
        .unwrap();
    assert_eq!(authenticated.native_outcome(), &Outcome::Completed(true));
    let (wire, claim, replay_limits) = authenticated.request();
    // Supplied verified evidence is independent of native execution.
    let cancel = filament_exact::Cancel::new();
    let report = fsl_replay::settle_verified_shadow(
        wire,
        &crate::empty_model_packages(),
        claim,
        fsl_replay::VerifiedShadow {
            success_checks: 1,
            refinement: fsl_replay::Refinement::NotExhausted,
        },
        replay_limits,
        &cancel,
    )
    .expect("the supplied bounded evidence settles against the genuine request");
    assert!(matches!(
        report.result(),
        fsl_replay::VerifiedShadowResult::Tested
    ));
    let held = binding(&package, &compiled, &generated, &node, &occurrence).unwrap();
    let changed_request = independent_body(&package, &compiled, "g");
    assert_ne!(
        fsl_replay::parity_obligation(held.body()).unwrap(),
        fsl_replay::parity_obligation(changed_request.preimage()).unwrap(),
        "a distinct checked composite claim changes the admitted identity"
    );
    let held_observation = observe(&package, &held, false);
    assert!(matches!(
        held.complete(changed_request.preimage(), held_observation),
        Err(CompositeBuildError::RetainedBodyMismatch)
    ));
    for member in 0..6 {
        let retained = binding(&package, &compiled, &generated, &node, &occurrence).unwrap();
        let original = independent_body(&package, &compiled, "f");
        let mut changed = observe(&package, &retained, false);
        match member {
            0 => changed.operands.swap(0, 1),
            1 => changed.value_limits.integer_bits -= 1,
            2 => changed.source.bytes.push(b' '),
            3 => changed.oracle_symbol.push_str("_other"),
            4 => changed.environment_symbol.push_str("_other"),
            5 => changed.staged_entries[0].1.push(0),
            _ => unreachable!(),
        }
        // Equal operands have equal bytes: use a genuine distinct supplied
        // value for this adverse observation rather than pretend swapping changed it.
        if member == 0 {
            changed.operands[0] = WitnessValue::Sequence(vec![WitnessValue::Integer(2)]);
        }
        assert!(
            matches!(
                retained.complete(original.preimage(), changed),
                Err(CompositeBuildError::GeneratedArtifactChanged)
            ),
            "independent native tie {member}"
        );
    }
    let mutant_binding = binding(&package, &compiled, &generated, &node, &occurrence).unwrap();
    let mutant = observe(&package, &mutant_binding, true);
    assert_eq!(
        mutant.outcome,
        Outcome::Completed(false),
        "real same-artifact mutation changed native execution"
    );
    let original_body = independent_body(&package, &compiled, "f");
    assert!(matches!(
        mutant_binding.complete(original_body.preimage(), mutant),
        Err(CompositeBuildError::GeneratedArtifactChanged)
    ));
    let mut stale = generated.clone();
    stale.artifacts[0].contents.push(' ');
    assert!(matches!(
        binding(&package, &compiled, &stale, &node, &occurrence),
        Err(CompositeBuildError::GeneratedArtifactChanged)
    ));
    let context_binding = binding(&package, &compiled, &generated, &node, &occurrence).unwrap();
    let context_request = independent_body(&package, &compiled, "f");
    let context_observation = observe(&package, &context_binding, false);
    let context_artifact = context_binding
        .complete(context_request.preimage(), context_observation)
        .unwrap();
    let fresh_binding = binding(&package, &compiled, &generated, &node, &occurrence).unwrap();
    let fresh_request = independent_body(&package, &compiled, "f");
    let fresh_observation = observe(&package, &fresh_binding, false);
    let fresh_artifact = fresh_binding
        .complete(fresh_request.preimage(), fresh_observation)
        .unwrap();
    let (mut changed_wire, _, fresh_limits) = fresh_artifact.request();
    changed_wire.byte_provision[0].2.push(b' ');
    assert!(matches!(
        context_artifact.check_sent_context(&changed_wire, fresh_limits),
        Err(CompositeBuildError::ContextMismatch)
    ));
}
