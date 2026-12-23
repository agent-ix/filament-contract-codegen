// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Agent-IX

//! Admitted scalar source-selection work controls.

use super::super::generate_contract_scalar_oracles;
use super::selected_scalar_key;
use super::source_selection_work;
use crate::core::contract_package::{
    routed_contract_lowering_profile, ContractDriverResultSelection, ContractRequestPosition,
    PackageItems,
};
use crate::oracle::claim::ClaimDisposition;
use filament_codegen_core::core::fsl_replay::compile_package;
use filament_contract_model::{
    CheckedNodeId, CheckedNodeTag, CheckedOccurrenceRole, CheckedPackageEvidence,
    CheckedPackageReadLimits, CheckedPackageV2, CheckedPackageV2ReadResult, CheckedSemanticNodeV2,
    CheckedTerm, ContractDependencies, ContractOccurrenceKeyV1, ContractPackageReadResult,
    ContractPackageV1, ContractPackageWireV1,
};
use fsl_foundation::SourceIdentity;
use fsl_replay_base::{bounds::ReplayLimits, limits::spine_limits::StageLimits};
use fsl_replay_spine::spine::{
    compile::{CompileRequest, CompileUnit},
    DependencyInput,
};
use ix_trace_rs::trace;

fn test_owner() -> (filament_exact::Bounds, filament_exact::StorageBudget) {
    (
        filament_exact::Bounds::new(
            fsl_foundation::setting::default_value_limits(),
            filament_exact::Cancel::new(),
        ),
        filament_exact::StorageBudget::new(filament_exact::StorageClass::Workspace, 1 << 28),
    )
}

fn application_identity(node: &CheckedSemanticNodeV2) -> Option<&str> {
    let CheckedTerm::Application { operation, .. } = &node.body else {
        return None;
    };
    operation.identity()
}

fn first_reference(node: &CheckedSemanticNodeV2) -> Option<&CheckedNodeId> {
    let CheckedTerm::Application { arguments, .. } = &node.body else {
        return None;
    };
    match arguments.first()? {
        CheckedTerm::Reference { target } => Some(target),
        _ => None,
    }
}

fn admitted_source(source: &str) -> CheckedPackageV2 {
    let (bounds, storage) = test_owner();
    let exec = fsl_foundation::exec::Exec::route_root(
        &bounds,
        fsl_foundation::exec::StorageOwner::new(storage, "test.package_items_compile"),
    );
    let compiled = compile_package(
        CompileRequest::new(
            CompileUnit {
                source: SourceIdentity::new("test", "package-items.native"),
                package_name: "package-items".to_owned(),
                path: "package-items.native",
                bytes: source.as_bytes(),
            },
            &fsl_model_intake::ModelPackageInput::new(),
            &DependencyInput::default(),
            StageLimits::default(),
            ReplayLimits::default(),
        ),
        &exec,
    )
    .expect("FSL compiles genuine scalar source");
    let mut evidence = CheckedPackageEvidence::new();
    evidence.support_feature("filament.value.complete/v1");
    match CheckedPackageV2::read(
        compiled.package().bytes(),
        CheckedPackageReadLimits::bounded(),
        &evidence,
    ) {
        CheckedPackageV2ReadResult::Admitted(package) => *package,
        other => panic!("IR must admit FSL output: {other:?}"),
    }
}

fn occurrence(checked: &CheckedPackageV2, node_id: &CheckedNodeId) -> ContractOccurrenceKeyV1 {
    let sources = checked
        .source_map()
        .iter()
        .filter(|source| {
            &source.node_id == node_id && source.role == CheckedOccurrenceRole::Expression
        })
        .collect::<Vec<_>>();
    let [source] = sources.as_slice() else {
        panic!("one genuine expression occurrence required");
    };
    ContractOccurrenceKeyV1 {
        node_id: node_id.clone(),
        role: source.role.clone(),
        ordinal: source.ordinal,
    }
}

fn own_result(
    checked: &CheckedPackageV2,
    application: &CheckedNodeId,
    conversion: Option<&CheckedNodeId>,
) -> ContractDriverResultSelection {
    ContractDriverResultSelection::OwnResult {
        application: occurrence(checked, application),
        conversion: conversion.map(|node_id| occurrence(checked, node_id)),
    }
}

fn admitted_case(
    requests: usize,
    unrelated: usize,
) -> (
    CheckedPackageV2,
    ContractPackageV1,
    Vec<ContractRequestPosition>,
) {
    let mut source = String::from(
        "language \"ix:native\" edition \"1-draft\";\n\
             profile v = \"filament.value.complete/v1\";\n",
    );
    for index in 0..requests {
        source.push_str(&format!(
            "function f{index} using v(a: Int[0, 9]): Int[0, 100] pure {{ a + {} }}\n",
            index + 1
        ));
    }
    for index in 0..unrelated {
        source.push_str(&format!(
            "function extra{index} using v(a: Int[0, 9]): Boolean pure {{ a < {} }}\n",
            index + 20
        ));
    }
    let checked = admitted_source(&source);
    let applications = checked
        .resolved_graph()
        .nodes
        .iter()
        .filter(|node| application_identity(node) == Some("filament.op.integer.add"))
        .collect::<Vec<_>>();
    assert_eq!(applications.len(), requests);
    let mut positions = Vec::new();
    for application in &applications {
        let conversions = checked
            .resolved_graph()
            .nodes
            .iter()
            .filter(|node| {
                application_identity(node) == Some("filament.op.numeric.narrow")
                    && first_reference(node) == Some(&application.node_id)
            })
            .collect::<Vec<_>>();
        let [conversion] = conversions.as_slice() else {
            panic!("one genuine result narrow per addition");
        };
        positions.push(ContractRequestPosition::DriverItem {
            node_id: application.node_id.clone(),
            result_selection: own_result(&checked, &application.node_id, Some(&conversion.node_id)),
        });
        positions.push(ContractRequestPosition::ContextRoot {
            node_id: conversion.node_id.clone(),
        });
    }
    for index in 0..unrelated {
        positions.push(ContractRequestPosition::ContextRoot {
            node_id: checked
                .resolved_graph()
                .nodes
                .iter()
                .find(|node| {
                    node.declaration.as_ref().is_some_and(|declaration| {
                        declaration.qualified_name.len() == 1
                            && declaration.qualified_name[0].as_ref() == format!("extra{index}")
                    })
                })
                .expect("unrelated FSL function")
                .node_id
                .clone(),
        });
    }
    let roots = positions
        .iter()
        .map(|position| position.node_id().clone())
        .collect::<Vec<_>>();
    let (bounds, storage) = test_owner();
    let lowered = checked
        .lower(
            &roots,
            &routed_contract_lowering_profile(),
            &bounds,
            &storage,
        )
        .expect("caller bounds admit these selected roots");
    let admitted = match ContractPackageWireV1::read(
        lowered.package.canonical_bytes().expect("FR-330 bytes"),
        CheckedPackageReadLimits::bounded(),
        &ContractDependencies::new(),
    ) {
        ContractPackageReadResult::Admitted(package) => package,
        other => panic!("genuine boundary family must admit: {other:?}"),
    };
    (checked, *admitted, positions)
}

/// The selected occurrence survives when lowering omits an independent sibling.
#[trace("FR-039-AC-2", "TC-053")]
#[test]
fn ir_1299_selected_scalar_key_uses_the_admitted_occurrence_frame() {
    let (checked, _, all_positions) = admitted_case(3, 0);
    let unsupported = checked
        .resolved_graph()
        .nodes
        .iter()
        .find(|node| {
            node.declaration.as_ref().is_some_and(|declaration| {
                declaration.qualified_name.len() == 1
                    && declaration.qualified_name[0].as_ref() == "f1"
            })
        })
        .expect("FSL middle function")
        .node_id
        .clone();
    let positions = vec![
        all_positions[0].clone(),
        all_positions[1].clone(),
        ContractRequestPosition::Excluded {
            node_id: unsupported,
        },
        all_positions[4].clone(),
        all_positions[5].clone(),
    ];
    let roots = positions
        .iter()
        .map(|position| position.node_id().clone())
        .collect::<Vec<_>>();
    let mut profile = routed_contract_lowering_profile();
    profile.supported_tags.remove(&CheckedNodeTag::Function);
    let (bounds, storage) = test_owner();
    let lowered = checked
        .lower(&roots, &profile, &bounds, &storage)
        .expect("caller bounds admit selected siblings");
    let admitted = match ContractPackageWireV1::read(
        lowered
            .package
            .canonical_bytes()
            .expect("lowered package bytes"),
        CheckedPackageReadLimits::bounded(),
        &ContractDependencies::new(),
    ) {
        ContractPackageReadResult::Admitted(package) => package,
        other => panic!("selected siblings admit: {other:?}"),
    };
    let (bounds, storage) = test_owner();
    let items = PackageItems::new(&checked, &admitted, &positions, &bounds, &storage)
        .expect("selected request keys correspond to admitted accounting");
    for request_index in [0, 2] {
        let node_id = items.driver_node(request_index).expect("selected driver");
        let selection = items.result_selection(request_index).expect("own result");
        assert_ne!(
            items.accounted_node(node_id),
            items.represented_node(node_id),
            "the selected sibling must cross distinct admitted IR frames"
        );
        assert!(
            selected_scalar_key(&admitted, &items, request_index, node_id, selection).is_some(),
            "FSL-selected application remains valid after independent sibling omission: {node_id:?}"
        );
    }
    let (generated, indexes) = generate_contract_scalar_oracles(
        &checked,
        &admitted,
        &positions,
        &[0, 2],
        &bounds,
        &storage,
    )
    .expect("two selected FSL scalar siblings generate");
    assert_eq!(indexes.len(), 2);
    for index in indexes {
        assert!(matches!(
            &generated.claim_map.items[index].result,
            ClaimDisposition::Generated(_)
        ));
    }
}

/// Provenance: IR-988 AC1-3; SR-16303 FND-003.
/// Counts only selected_scalar_key's source selection, not owner closure/index work.
#[test]
fn ir_988_scalar_source_selections_use_retained_occurrences() {
    let mut measured = Vec::new();
    for requests in [2, 4, 8] {
        for unrelated in [4, 8, 16] {
            let (source, admitted, positions) = admitted_case(requests, unrelated);
            let selected = (0..requests).collect::<Vec<_>>();
            let (bounds, storage) = test_owner();
            source_selection_work::take();
            let (generated, indexes) = generate_contract_scalar_oracles(
                &source, &admitted, &positions, &selected, &bounds, &storage,
            )
            .expect("genuine selected scalar generation");
            let work = source_selection_work::take();
            assert_eq!(indexes.len(), requests);
            assert_eq!(generated.claim_map.items.len(), requests);
            for index in indexes {
                let ClaimDisposition::Generated(claim) = &generated.claim_map.items[index].result
                else {
                    panic!("each genuine selected conversion must generate");
                };
                assert_eq!(
                    &claim.contract_package_identity,
                    &admitted.wire().package.source
                );
                assert!(!claim.checked_bounds.is_empty());
                assert!(!claim.source_map.is_empty());
                assert!(!claim.oracle_source.is_empty());
            }
            let graph_nodes = admitted.wire().semantic_graph.nodes.len();
            let source_entries = admitted.wire().source_map.nodes.len();
            println!(
                "scalar_sources K={requests} R={unrelated} G={graph_nodes} S={source_entries} whole_map_visits={} indexed_lookups={} application_occurrences={} conversion_occurrences={}",
                work.whole_map_visits,
                work.indexed_lookups,
                work.application_occurrences,
                work.conversion_occurrences
            );
            if let Some(directory) = std::env::var_os("IR988_SCALAR_BOUNDARY_OUTPUT_DIR") {
                let directory = std::path::PathBuf::from(directory);
                std::fs::create_dir_all(&directory).expect("evidence directory");
                std::fs::write(
                    directory.join(format!("k{requests}-r{unrelated}.txt")),
                    format!("{generated:#?}"),
                )
                .expect("complete scalar artifact and claim output");
            }
            measured.push((requests, unrelated, work));
        }
    }
    // Capture every cell and its complete output before enforcing the resource
    // regression, so the historical algorithm produces all nine RED receipts.
    for (requests, unrelated, work) in measured {
        assert_eq!(
            work.whole_map_visits, 0,
            "K={requests} R={unrelated}: no whole-map selection scan"
        );
        assert_eq!(
            work.indexed_lookups,
            2 * requests,
            "one owner lookup per application and conversion"
        );
        assert_eq!(
            work.application_occurrences, requests,
            "one admitted application occurrence per request"
        );
        assert_eq!(
            work.conversion_occurrences, requests,
            "one admitted conversion occurrence per request"
        );
    }
}
