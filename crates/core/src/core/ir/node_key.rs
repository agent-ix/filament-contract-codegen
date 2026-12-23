// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Agent-IX

//! Convert an admitted IR node identity to the exact structural key used by FSL.

use filament_contract_model::{CheckedNodeId, CheckedOperandEntry};
use filament_exact::{Bounds, Stop, StorageBudget};

/// Resolve identities in the node table of an already checked producer document.
pub fn producer_node_keys(
    bytes: &[u8],
    bounds: &Bounds,
    storage: &StorageBudget,
) -> Result<Option<fsl_package::wire_id::WireGraph>, Stop> {
    let document: serde_json::Value = match serde_json::from_slice(bytes) {
        Ok(document) => document,
        Err(_) => return Ok(None),
    };
    let Some(nodes) = document
        .get("semantic_graph")
        .and_then(|graph| graph.get("nodes"))
        .and_then(serde_json::Value::as_array)
    else {
        return Ok(None);
    };
    let Some(ids) = nodes
        .iter()
        .map(|node| serde_json::from_value::<CheckedNodeId>(node.get("node_id")?.clone()).ok())
        .collect::<Option<Vec<_>>>()
    else {
        return Ok(None);
    };
    let Some(rows) = document
        .get("semantic_graph")
        .and_then(|graph| graph.get("operand_rows"))
        .and_then(|rows| {
            serde_json::from_value::<Vec<Vec<CheckedOperandEntry>>>(rows.clone()).ok()
        })
    else {
        return Ok(None);
    };
    match fsl_package::wire_id::WireGraph::with_operand_rows(&ids, &rows, bounds, storage) {
        Ok(graph) => Ok(Some(graph)),
        Err(fsl_package::wire_id::WireIdError::Stopped(stop)) => Err(stop),
        Err(_) => Ok(None),
    }
}

/// Emit a typed IR identity without recursion or a digest adaptation.
pub fn render_checked_node_id(key: &CheckedNodeId) -> Option<String> {
    enum Step<'a> {
        Visit(&'a CheckedNodeId, bool),
        Text(&'a str),
        Index(u64),
        Operand(u64),
        Dependency(&'a str, u64),
        Finish {
            package: &'a str,
            ordinal: u64,
            len: usize,
            root: bool,
        },
    }

    let mut pending = vec![Step::Visit(key, true)];
    let mut rendered = Vec::new();
    while let Some(step) = pending.pop() {
        match step {
            Step::Visit(key, root) => {
                let segments = &key.path;
                pending.push(Step::Finish {
                    package: &key.package,
                    ordinal: key.ordinal,
                    len: segments.len(),
                    root,
                });
                for segment in segments.iter().rev() {
                    match segment {
                        filament_contract_model::CheckedNodePathSegment::Name(text) => {
                            pending.push(Step::Text(text))
                        }
                        filament_contract_model::CheckedNodePathSegment::Node(child) => {
                            pending.push(Step::Visit(child, false))
                        }
                        filament_contract_model::CheckedNodePathSegment::Operand(slot) => {
                            pending.push(Step::Operand(*slot))
                        }
                        filament_contract_model::CheckedNodePathSegment::Index(index) => {
                            pending.push(Step::Index(*index))
                        }
                        filament_contract_model::CheckedNodePathSegment::Dependency {
                            package,
                            node,
                        } => pending.push(Step::Dependency(package, *node)),
                    }
                }
            }
            Step::Text(text) => rendered.push(format!(
                "filament_contract_model::CheckedNodePathSegment::Name({text:?}.into())"
            )),
            Step::Operand(slot) => rendered.push(format!(
                "filament_contract_model::CheckedNodePathSegment::Operand({slot})"
            )),
            Step::Index(index) => rendered.push(format!(
                "filament_contract_model::CheckedNodePathSegment::Index({index})"
            )),
            Step::Dependency(package, node) => rendered.push(format!(
                "filament_contract_model::CheckedNodePathSegment::Dependency {{ package: {package:?}.into(), node: {node} }}"
            )),
            Step::Finish {
                package,
                ordinal,
                len,
                root,
            } => {
                let start = rendered.len().checked_sub(len)?;
                let path = rendered.split_off(start).join(", ");
                let expression = format!("filament_contract_model::CheckedNodeId {{ package: {package:?}.into(), path: vec![{path}], ordinal: {ordinal} }}");
                rendered.push(if root { expression } else { format!("filament_contract_model::CheckedNodePathSegment::Node(std::sync::Arc::new({expression}))") });
            }
        }
    }
    match rendered.pop() {
        Some(value) if rendered.is_empty() => Some(value),
        _ => None,
    }
}
