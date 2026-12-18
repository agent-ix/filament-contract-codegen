// SPDX-License-Identifier: AGPL-3.0-or-later
//! AOT metadata controls against the real admitted lowering path.

use filament_contract_codegen::aot::{
    prepare_translation_metadata, AdmittedInput, EntryOutcome, PackageAbi, PreparationError,
    PreparationRequest, PreparedEntry, ProducerIdentity, ReleaseRefusal, StaticCheckpointFamily,
};
use filament_contract_codegen::core::contract_package::routed_contract_lowering_profile;
use filament_contract_codegen::replay::{
    compile_package, CompileRequest, CompileUnit, DependencyInput, ReplayLimits, StageLimits,
};
use filament_contract_model::{
    CheckedNodeId, CheckedPackageEvidence, CheckedPackageReadLimits, CheckedPackageV2,
    CheckedPackageV2ReadResult, CheckedTerm,
};
use filament_exact::{Cancel, CancelCause};
use fsl_eval::execution::{PrepareFailure, PrepareLimits, PrepareMeter};
use fsl_foundation::SourceIdentity;
use ix_trace_rs::trace;

const SOURCE: &str = "language \"ix:native\" edition \"1-draft\";\n\
    profile v = \"filament.value.complete/v1\";\n\
    function p using v(x: Int[0, 9]): Boolean pure { x < 5 and x >= 0 and x != 8 }\n\
    function good using v(x: Int[0, 9]): Boolean pure { x < 5 }\n\
    function hidden using v(x: Int[0, 9]): Boolean pure { x + 1 > 0 }\n\
    function bad using v(x: Int[0, 9]): Boolean pure { hidden(x) }\n";

fn admitted() -> CheckedPackageV2 {
    let compiled = compile_package(CompileRequest::new(
        CompileUnit {
            source: SourceIdentity::new("test", "aot.native"),
            package_name: "aot".into(),
            path: "aot.native",
            bytes: SOURCE.as_bytes(),
        },
        &fsl_model_intake::ModelPackageInput::new(),
        &DependencyInput::default(),
        StageLimits::default(),
        ReplayLimits::default(),
    ))
    .expect("FSL checks the fixture");
    let mut evidence = CheckedPackageEvidence::new();
    evidence.support_feature("filament.value.complete/v1");
    match CheckedPackageV2::read(
        compiled.package().bytes(),
        CheckedPackageReadLimits::bounded(),
        &evidence,
    ) {
        CheckedPackageV2ReadResult::Admitted(package) => *package,
        other => panic!("IR admits fixture: {other:?}"),
    }
}

fn function(source: &CheckedPackageV2, name: &str) -> CheckedNodeId {
    source
        .resolved_graph()
        .nodes
        .iter()
        .find(|node| {
            node.node_tag.as_ref() == "function"
                && node.declaration.as_ref().is_some_and(|declaration| {
                    declaration.qualified_name.len() == 1
                        && declaration.qualified_name[0].as_ref() == name
                })
        })
        .expect("named checked function")
        .node_id
        .clone()
}

fn producer() -> ProducerIdentity {
    ProducerIdentity {
        generator: "fixture-generator".into(),
        toolchain: "fixture-rust-options".into(),
        target: "fixture-target".into(),
    }
}

fn supported(outcome: &EntryOutcome) -> &PreparedEntry {
    match outcome {
        EntryOutcome::Supported(entry) => entry,
        other => panic!("expected supported entry: {other:?}"),
    }
}

#[trace("FR-060-AC-1", "FR-060-AC-2", "FR-060-AC-4", "FR-060-AC-5")]
#[test]
fn per_entry_qualification_preserves_transitive_occurrences_and_bytes() {
    let source = admitted();
    let p = function(&source, "p");
    let bad = function(&source, "bad");
    let entries = [p.clone(), bad.clone()];
    let lowered = source.lower(&entries, &routed_contract_lowering_profile());
    let lowered = lowered.package.wire().expect("complete FR-330 lowering");
    let abi = PackageAbi::from_owner(&b"fixture-abi"[..]).unwrap();
    let producer = producer();
    let limits = PrepareLimits::DEFAULT;
    let cancel = Cancel::new();
    let request = PreparationRequest {
        primary: AdmittedInput {
            source: &source,
            lowered,
        },
        dependencies: &[],
        entries: &entries,
        abi: &abi,
        producer: &producer,
    };
    let outcomes =
        prepare_translation_metadata(&request, &mut PrepareMeter::new(&limits, &cancel)).unwrap();
    let prepared = supported(&outcomes[0]);
    assert_eq!(
        prepared.metadata().binding.declaration.accounting_identity,
        "filament.value.accounting/v2"
    );
    let EntryOutcome::Unsupported(ref unsupported) = outcomes[1] else {
        panic!("transitive addition must be unsupported: {:?}", outcomes[1]);
    };
    assert_eq!(
        unsupported.tuple.operation,
        filament_contract_codegen::aot::Axis::Value("filament.op.integer.add".into())
    );
    assert_eq!(
        &source.source_map()[unsupported.occurrence.source_map_index],
        &unsupported.occurrence.occurrence
    );
    let Some(CheckedTerm::Aggregate { members, .. }) = source.term(&p) else {
        panic!("function has checked body");
    };
    let body = members
        .iter()
        .find_map(|member| match member {
            CheckedTerm::Binding { name, value, .. } if name.as_ref() == "body" => {
                match value.as_ref() {
                    CheckedTerm::Reference { target } => Some(target),
                    _ => None,
                }
            }
            _ => None,
        })
        .expect("body root");
    assert!(
        prepared
            .checkpoints()
            .sites
            .iter()
            .any(|site| site.family == StaticCheckpointFamily::Span
                && source.structural_key(&site.occurrence.occurrence.node_id)
                    == source.structural_key(body)),
        "EB-14 body-root span is bound to the checked occurrence"
    );
    for site in &prepared.checkpoints().sites {
        assert_eq!(
            &site.occurrence.occurrence,
            &source.source_map()[site.occurrence.source_map_index]
        );
    }
    let reversed = [bad, p];
    let reverse_request = PreparationRequest {
        entries: &reversed,
        ..request
    };
    let reverse =
        prepare_translation_metadata(&reverse_request, &mut PrepareMeter::new(&limits, &cancel))
            .unwrap();
    assert_eq!(prepared.artifact(), supported(&reverse[1]).artifact());
    assert_eq!(
        prepared.map_artifact(),
        supported(&reverse[1]).map_artifact()
    );
}

#[trace("FR-060-AC-3")]
#[test]
fn release_validates_the_complete_binding_and_checkpoint_set() {
    let source = admitted();
    let entries = [function(&source, "p"), function(&source, "good")];
    let lowering = source.lower(&entries, &routed_contract_lowering_profile());
    let abi = PackageAbi::from_owner(&b"fixture-abi"[..]).unwrap();
    let producer = producer();
    let limits = PrepareLimits::DEFAULT;
    let cancel = Cancel::new();
    let request = PreparationRequest {
        primary: AdmittedInput {
            source: &source,
            lowered: lowering.package.wire().unwrap(),
        },
        dependencies: &[],
        entries: &entries,
        abi: &abi,
        producer: &producer,
    };
    let outcomes =
        prepare_translation_metadata(&request, &mut PrepareMeter::new(&limits, &cancel)).unwrap();
    let first = supported(&outcomes[0]);
    let second = supported(&outcomes[1]);
    assert_eq!(
        first.admit_release(&abi, first.metadata(), first.checkpoints()),
        Ok(())
    );
    let wrong_abi = PackageAbi::from_owner(&b"other-abi"[..]).unwrap();
    assert_eq!(
        first.admit_release(&wrong_abi, first.metadata(), first.checkpoints()),
        Err(ReleaseRefusal::Abi)
    );
    assert_eq!(
        first.admit_release(&abi, second.metadata(), second.checkpoints()),
        Err(ReleaseRefusal::Binding)
    );
    assert_eq!(
        first.admit_release(&abi, first.metadata(), second.checkpoints()),
        Err(ReleaseRefusal::Binding)
    );
    let mut map = first.checkpoints().clone();
    assert!(map.sites.pop().is_some());
    assert_eq!(
        first.admit_release(&abi, first.metadata(), &map),
        Err(ReleaseRefusal::Checkpoints)
    );
    let mut artifact = first.metadata().clone();
    artifact.binding.producer.target = "other-target".into();
    assert_eq!(
        first.admit_release(&abi, &artifact, first.checkpoints()),
        Err(ReleaseRefusal::Binding)
    );
    artifact = first.metadata().clone();
    artifact.format = "unknown".into();
    assert_eq!(
        first.admit_release(&abi, &artifact, first.checkpoints()),
        Err(ReleaseRefusal::Format)
    );
}

#[trace("FR-060-AC-5")]
#[test]
fn preparation_uses_exact_owner_limits_and_cancellation() {
    let source = admitted();
    let entries = [function(&source, "p")];
    let lowered = source.lower(&entries, &routed_contract_lowering_profile());
    let abi = PackageAbi::from_owner(&b"fixture-abi"[..]).unwrap();
    let producer = producer();
    let request = PreparationRequest {
        primary: AdmittedInput {
            source: &source,
            lowered: lowered.package.wire().unwrap(),
        },
        dependencies: &[],
        entries: &entries,
        abi: &abi,
        producer: &producer,
    };
    let limits = PrepareLimits::DEFAULT;
    let cancel = Cancel::new();
    let outcomes =
        prepare_translation_metadata(&request, &mut PrepareMeter::new(&limits, &cancel)).unwrap();
    let prepared = supported(&outcomes[0]);
    let exact = PrepareLimits {
        compile_work_units: prepared.metadata().nodes.len().try_into().unwrap(),
        code_bytes: (prepared.artifact().contents.len() + prepared.map_artifact().contents.len())
            .try_into()
            .unwrap(),
    };
    assert!(
        prepare_translation_metadata(&request, &mut PrepareMeter::new(&exact, &cancel)).is_ok()
    );
    let short = PrepareLimits {
        compile_work_units: exact.compile_work_units - 1,
        ..exact
    };
    assert!(matches!(
        prepare_translation_metadata(&request, &mut PrepareMeter::new(&short, &cancel)),
        Err(PreparationError::Prepare(PrepareFailure::Limit(_)))
    ));
    let short_bytes = PrepareLimits {
        code_bytes: exact.code_bytes - 1,
        ..exact
    };
    assert!(matches!(
        prepare_translation_metadata(&request, &mut PrepareMeter::new(&short_bytes, &cancel)),
        Err(PreparationError::Prepare(PrepareFailure::Limit(_)))
    ));
    cancel.cancel(CancelCause::Requested);
    assert!(matches!(
        prepare_translation_metadata(&request, &mut PrepareMeter::new(&exact, &cancel)),
        Err(PreparationError::Prepare(PrepareFailure::Cancelled(
            CancelCause::Requested
        )))
    ));
}
