// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Agent-IX

//! Admitted narrowing control plus a defensive term-only control for opaque
//! operation metadata. The fixture extension is authored here; it carries no
//! claim of FSL compilation or generated oracle behavior.

use super::Graph;
use super::{narrowing, references, Narrowing};
use crate::core::canonical;
use filament_contract_model::{
    ApplicationOperator, CheckedNodeId, CheckedPackageEvidence, CheckedPackageReadLimits,
    CheckedPackageV2, CheckedPackageV2ReadResult, CheckedTerm,
};
use ix_trace_rs::trace;
use serde_json::{json, Value};
use std::{fs, path::PathBuf};

fn owners() -> (filament_exact::Bounds, filament_exact::StorageBudget) {
    (
        filament_exact::Bounds::new(
            fsl_foundation::setting::default_value_limits(),
            filament_exact::Cancel::new(),
        ),
        filament_exact::StorageBudget::new(filament_exact::StorageClass::Workspace, 1 << 28),
    )
}

// The published-fixture evidence helpers, mounted here as this module's own instance.
#[allow(clippy::duplicate_mod)] // each tests module holds its own instance of the shared helper
#[path = "../../../../../../tests/checked_package_support/evidence.rs"]
mod checked_package_evidence;

#[allow(clippy::duplicate_mod)] // shared test draft writer mounted in each test module
#[path = "../../../../../../tests/checked_package_support/draft_rows.rs"]
mod draft_rows;

// Exact full-key substitution in an authored draft; no IDs are fabricated.
fn replace_key(value: &mut Value, old: &Value, new: &Value) {
    if value == old {
        *value = new.clone();
        return;
    }
    match value {
        Value::Array(items) => {
            for item in items {
                replace_key(item, old, new);
            }
        }
        Value::Object(items) => {
            for item in items.values_mut() {
                replace_key(item, old, new);
            }
        }
        _ => {}
    }
}

// The authored fixture assigns a new structural path when its application body changes.
fn rekey_application(wire: &mut Value, old: &CheckedNodeId) -> CheckedNodeId {
    let mut key = serde_json::to_value(old).unwrap();
    key["path"]
        .as_array_mut()
        .unwrap()
        .push(json!("metadata-change"));
    let key: CheckedNodeId = serde_json::from_value(key).unwrap();
    replace_key(
        wire,
        &serde_json::to_value(old).unwrap(),
        &serde_json::to_value(&key).unwrap(),
    );
    key
}

fn encode_draft(wire: &Value) -> Vec<u8> {
    let mut authored = wire.clone();
    let package = authored["name"].as_str().unwrap().to_owned();
    let mut rows = Vec::new();
    for node in authored["semantic_graph"]["nodes"].as_array_mut().unwrap() {
        let mut row = Vec::new();
        draft_rows::author_row(&package, node, &mut row);
        rows.push(row);
    }
    authored["semantic_graph"]["operand_rows"] = json!(rows);
    canonical::content_bytes(&authored).unwrap()
}

fn read(bytes: &[u8], evidence: &CheckedPackageEvidence, label: &str) -> CheckedPackageV2 {
    match CheckedPackageV2::read(bytes, CheckedPackageReadLimits::bounded(), evidence) {
        CheckedPackageV2ReadResult::Admitted(package) => *package,
        other => panic!("{label}_NOT_ADMITTED {other:?}"),
    }
}

// Suite-only: FR-014-AC-27 also requires generated bounds and descriptor
// behavior, which this direct narrowing control does not exercise.
#[trace("TC-024")]
#[test]
fn opaque_operation_member_does_not_add_a_consumer_to_true_narrowing() {
    let root = PathBuf::from(std::env::var_os("FSPEC_DIR").expect("published FSpec checkout"))
        .join("proposals/checked-package-v2");
    let mut wire: Value = serde_json::from_slice(
        &fs::read(root.join("fixtures/positive-operation-identities.json")).unwrap(),
    )
    .unwrap();
    let mut evidence = CheckedPackageEvidence::new();
    evidence.support_feature("filament.value.complete/v1");
    // The fixture's model-root owner is resolved from the domain document FSpec publishes
    // for it, as for every published fixture read.
    checked_package_evidence::retain_selected_document(
        &PathBuf::from(std::env::var_os("FSPEC_DIR").expect("published FSpec checkout")),
        "positive-operation-identities.json",
        &mut evidence,
    );
    let original_bytes = canonical::content_bytes(&wire).unwrap();
    let original = read(&original_bytes, &evidence, "ORIGINAL");
    // Extend a detached inspection draft, then explicitly author its new local
    // operand rows at encode_draft. Unchanged published bytes were admitted above.
    let (bounds, storage) = owners();
    let frame =
        fsl_package::wire_id::WireGraph::of_package_value(&wire, &bounds, &storage).unwrap();
    // Equal literal nodes can refer to different operands in their holders' rows.
    for (holder, node) in wire["semantic_graph"]["nodes"]
        .as_array_mut()
        .unwrap()
        .iter_mut()
        .enumerate()
    {
        *node = frame
            .document_value_in_row(holder, node, &bounds, &storage)
            .unwrap();
    }
    let target = original.resolved_graph().nodes.iter().find(|n| matches!(original.term(&n.node_id),
        Some(CheckedTerm::Application { operation, .. }) if operation.identity() == Some("filament.op.integer.mul"))).unwrap();
    let bound = original
        .resolved_graph()
        .nodes
        .iter()
        .find(|n| {
            n.node_tag.as_ref() == "bounded_domain" && n.semantic_form.as_ref() == "integer_range"
        })
        .unwrap();
    let bound_body = serde_json::to_value(&bound.body).unwrap();
    assert_eq!(bound_body["members"][0]["value"]["value"], "-9");
    assert_eq!(bound_body["members"][1]["value"]["value"], "9");
    let catalogue: Value = serde_json::from_str(
        filament_verification_contracts::operation_catalog::CHECKED_OPERATION_CATALOG_V1,
    )
    .unwrap();
    let entry = catalogue["operations"]
        .as_array()
        .unwrap()
        .iter()
        .find(|e| e["identity"] == "filament.op.numeric.narrow")
        .unwrap();
    assert_eq!(entry["operator"], "convert");
    assert_eq!(entry["operands"], json!(["exact_numeric"]));
    assert_eq!(entry["result"], "member");
    assert_eq!(entry["member"], "type_argument");
    assert_eq!(entry["laws"], json!([]));
    assert_eq!(entry["mode"], Value::Null);
    assert_eq!(entry["leaves"], Value::Null);
    // Retain the published member record's actual shape, changing its target.
    let mut member = wire["semantic_graph"]["nodes"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|node| node["body"]["operation"].get("member"))
        .find(|m| m["kind"] == entry["member"])
        .unwrap()
        .clone();
    member["declaration"] = serde_json::to_value(&bound.node_id).unwrap();
    let mut narrow = target.clone();
    narrow.semantic_form = "conversion".into();
    narrow.semantic_type = bound.node_id.clone();
    // `CheckedTerm` is read from node-id RawValues, which a buffered tagged-enum decode cannot
    // supply, so the authored body is written onto the node's wire form directly.
    let narrow_body = json!({
        "term": "application", "operator": entry["operator"],
        "operation": {"identity": entry["identity"], "laws": entry["laws"],
            "mode": entry["mode"], "member": member, "leaves": []},
        "result_type": bound.node_id, "arguments": [{"term":"reference", "target":target.node_id}]
    });
    narrow.dependencies = vec![target.node_id.clone(), bound.node_id.clone()];
    narrow.dependencies.sort();
    // The source key here is only a provisional selector on a detached draft.
    // A public candidate is installed before the node enters the draft graph.
    let key: CheckedNodeId = serde_json::from_value(json!({
        "package": original.name(), "path": ["test", "opaque-narrowing"], "ordinal": 0
    }))
    .unwrap();
    narrow.node_id = key.clone();
    assert!(original
        .resolved_graph()
        .nodes
        .iter()
        .all(|n| n.node_id != key));
    let mut narrow_wire = serde_json::to_value(&narrow).unwrap();
    narrow_wire["body"] = narrow_body;
    wire["semantic_graph"]["nodes"]
        .as_array_mut()
        .unwrap()
        .push(narrow_wire);
    // This is an authored fixture extension, not a claim that FSL compiled it.
    // Reuse a genuine published expression locus for the additional occurrence.
    for occurrence in original
        .source_map()
        .iter()
        .filter(|s| s.node_id == target.node_id)
    {
        let mut occurrence = occurrence.clone();
        occurrence.node_id = key.clone();
        wire["source_map"]
            .as_array_mut()
            .unwrap()
            .push(serde_json::to_value(occurrence).unwrap());
    }
    let baseline_bytes = encode_draft(&wire);
    let baseline = read(&baseline_bytes, &evidence, "TRUE_NARROW_BASELINE");
    let opaque_node = baseline.resolved_graph().nodes.iter().find(|n| matches!(baseline.term(&n.node_id),
        Some(CheckedTerm::Application { operation, .. }) if operation.identity() == Some("filament.op.integer.add"))).unwrap();
    let CheckedTerm::Application { operation, .. } = &opaque_node.body else {
        panic!("admitted opaque node is an application");
    };
    assert!(serde_json::to_value(operation).unwrap()["member"].is_null());
    let node = wire["semantic_graph"]["nodes"]
        .as_array_mut()
        .unwrap()
        .iter_mut()
        .find(|n| n["node_id"] == serde_json::to_value(&opaque_node.node_id).unwrap())
        .unwrap();
    node["body"]["operation"]["member"] = json!({"term":"reference", "target":target.node_id});
    let opaque_key = rekey_application(&mut wire, &opaque_node.node_id);
    let mutated_bytes = encode_draft(&wire);
    // Closed operation metadata is rejected by the public reader. Exercise the
    // defensive child walker on the detached term, without claiming admission.
    assert!(matches!(
        CheckedPackageV2::read(
            &mutated_bytes,
            CheckedPackageReadLimits::bounded(),
            &evidence
        ),
        CheckedPackageV2ReadResult::Refused(_)
    ));
    let opaque_body = wire["semantic_graph"]["nodes"]
        .as_array()
        .unwrap()
        .iter()
        .find(|node| node["node_id"] == serde_json::to_value(&opaque_key).unwrap())
        .unwrap()["body"]
        .clone();
    let opaque_term: CheckedTerm =
        serde_json::from_str(&serde_json::to_string(&opaque_body).unwrap()).unwrap();
    assert!(
        !references(Some(&opaque_term), &target.node_id),
        "metadata is not a semantic child"
    );
    assert_eq!(
        baseline.resolved_graph().nodes.len(),
        original.resolved_graph().nodes.len() + 1
    );
    {
        let (package, add_key) = (&baseline, &opaque_node.node_id);
        let (bounds, storage) = owners();
        let graph =
            Graph::from_checked(package, &bounds, &storage).expect("admitted source graph frame");
        let Some(CheckedTerm::Application {
            temporal_profile: _,
            operator: ApplicationOperator::Convert,
            operation,
            arguments,
            result_type,
        }) = graph.term(&key)
        else {
            panic!("genuine narrowing application must survive strict admission")
        };
        assert_eq!(operation.identity(), entry["identity"].as_str());
        assert_eq!(result_type, &bound.node_id);
        assert!(
            matches!(arguments.as_slice(), [CheckedTerm::Reference { target: id }]
            if id == &target.node_id)
        );
        assert!(
            references(graph.term(&key), &target.node_id),
            "true argument consumes the target"
        );
        match narrowing(&graph, &target.node_id) {
            Narrowing::To(bounds) => {
                assert_eq!(bounds.len(), 1, "one genuine narrowing bound");
                assert_eq!(bounds[0].node_id, bound.node_id);
                assert_eq!(bounds[0], bound);
            }
            Narrowing::Mixed => panic!("metadata must not create a second semantic consumer"),
            Narrowing::Unnarrowed => panic!("true narrowing argument must remain a consumer"),
        }
        assert!(
            !references(graph.term(add_key), &target.node_id),
            "opaque operation metadata is not a semantic child"
        );
        assert_eq!(
            graph.node(add_key).expect("admitted add").dependencies,
            opaque_node.dependencies,
            "opaque metadata does not change graph dependencies"
        );
        assert_eq!(
            graph
                .node(&target.node_id)
                .expect("admitted target")
                .dependencies,
            target.dependencies
        );
        assert_eq!(
            graph.node(&key).expect("admitted conversion").dependencies,
            narrow.dependencies
        );
    }
    // Positive discriminator: a real argument reference, unlike metadata,
    // creates an additional semantic consumer alongside the true narrowing.
    let node = wire["semantic_graph"]["nodes"]
        .as_array_mut()
        .unwrap()
        .iter_mut()
        .find(|node| node["node_id"] == serde_json::to_value(&opaque_key).unwrap())
        .unwrap();
    node["body"]["operation"]["member"] = Value::Null;
    node["body"]["arguments"][0] = json!({"term":"reference", "target":target.node_id});
    node["dependencies"] = json!([target.node_id]);
    let semantic_key = rekey_application(&mut wire, &opaque_key);
    let semantic_bytes = encode_draft(&wire);
    let semantic = read(&semantic_bytes, &evidence, "TRUE_NARROW_SEMANTIC");
    assert_eq!(
        semantic.resolved_graph().nodes.len(),
        baseline.resolved_graph().nodes.len()
    );
    let (bounds, storage) = owners();
    let graph = Graph::from_checked(&semantic, &bounds, &storage)
        .expect("admitted semantic source graph frame");
    assert!(references(graph.term(&key), &target.node_id));
    assert!(
        references(graph.term(&semantic_key), &target.node_id),
        "a true argument reference must create another consumer"
    );
    assert!(
        matches!(narrowing(&graph, &target.node_id), Narrowing::Mixed),
        "a real non-conversion consumer makes the narrowing shared"
    );
    assert_eq!(
        graph
            .node(&semantic_key)
            .expect("semantic add")
            .dependencies,
        vec![target.node_id.clone()]
    );
    let Some(CheckedTerm::Application {
        operation,
        arguments,
        ..
    }) = graph.term(&semantic_key)
    else {
        panic!("semantic sibling must remain an application")
    };
    assert!(matches!(&arguments[0], CheckedTerm::Reference {target: id} if id == &target.node_id));
    assert_eq!(
        serde_json::to_value(operation).unwrap()["member"],
        Value::Null
    );
}
