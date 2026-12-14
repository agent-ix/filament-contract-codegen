// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Agent-IX

//! Typed access to admitted state-frame graph nodes and operation payloads.

use filament_contract_model::{
    CheckedNodeId, CheckedNodeKind, CheckedPackageV2, CheckedTerm, LiteralKind, StateForm,
};
use ix_trace_rs::implements;

use super::checked_term::{aggregate_members, bound_members, literal, reference};
use super::clause::ClauseGraphView;

/// Whether an admitted state clause belongs to an imported model-operation clause list.
///
/// Operation-clause consumers share this check so imported clauses cannot be treated as ordinary
/// local clauses by one reader while another refuses them.
#[implements("FSpec-FR-341-AC-21")]
pub fn is_imported_operation_clause(package: &CheckedPackageV2, clause: &CheckedNodeId) -> bool {
    matches!(
        package.term(clause),
        Some(CheckedTerm::Application { operation, .. })
            if operation.imported_operation_clause().ok().flatten().is_some()
    )
}

/// A graph node's checked shape, independent of its body representation.
pub struct NodeShape<'a> {
    pub kind: CheckedNodeKind,
    pub tag: &'a str,
    pub form: &'a str,
}

impl<'g> ClauseGraphView<'g> {
    pub fn term(&self, id: &CheckedNodeId) -> Option<&'g CheckedTerm> {
        self.package().term(id)
    }

    pub fn shape(&self, id: &CheckedNodeId) -> Option<NodeShape<'g>> {
        let node = self.node(id)?;
        Some(NodeShape {
            kind: self.kind(id)?,
            tag: &node.node_tag,
            form: &node.semantic_form,
        })
    }

    /// `term` itself when inline, else the node a `reference` term names.
    pub fn follow(&self, term: &'g CheckedTerm, parent: &'g CheckedNodeId) -> Option<Located<'g>> {
        let CheckedTerm::Reference { target } = term else {
            return Some(Located {
                id: parent,
                referenced_node: None,
                body: term,
            });
        };
        let node = self.node(target)?;
        Some(Located {
            id: &node.node_id,
            referenced_node: Some(&node.node_id),
            body: self.package().term(&node.node_id)?,
        })
    }

    /// The typed operation scope named by an anchor's context, operation and frame.
    pub fn scope(&self, anchor: &CheckedNodeId) -> Option<FrameScope> {
        if self.kind(anchor)? != CheckedNodeKind::State(StateForm::OperationAnchor) {
            return None;
        }
        let members = unpointed_anchor_members(self.term(anchor)?)?;
        let [context, operation, frame] =
            bound_members(members, ["context", "operation", "frame"])?;
        let object = reference(context)?.clone();
        let frame = reference(frame)?.clone();
        if self.kind(&frame)? != CheckedNodeKind::State(StateForm::Frame) {
            return None;
        }
        Some(FrameScope {
            operation: literal(operation, LiteralKind::Text)?.to_owned(),
            object,
            anchor: anchor.clone(),
            frame,
        })
    }
}

fn unpointed_anchor_members(term: &CheckedTerm) -> Option<&[CheckedTerm; 3]> {
    let CheckedTerm::OperationAnchorBody(body) = term else {
        return None;
    };
    body.execution_point.is_none().then_some(&body.members)
}

/// A term resolved to the node holding it, if it names one.
pub struct Located<'g> {
    pub id: &'g CheckedNodeId,
    pub referenced_node: Option<&'g CheckedNodeId>,
    pub body: &'g CheckedTerm,
}

/// The selected operation and frame declaration identities.
pub struct FrameScope {
    pub operation: String,
    pub object: CheckedNodeId,
    pub anchor: CheckedNodeId,
    pub frame: CheckedNodeId,
}

/// The catalog identity of a checked application.
pub fn application_identity(body: &CheckedTerm) -> Option<&str> {
    let CheckedTerm::Application { operation, .. } = body else {
        return None;
    };
    operation.identity()
}

/// The clause kind carried by a checked state-clause application.
pub fn clause_kind(body: &CheckedTerm) -> Option<&str> {
    let CheckedTerm::Application { operation, .. } = body else {
        return None;
    };
    Some(operation.state_clause_kind().ok()??.as_wire())
}

/// The selected field declaration and name of a record projection.
pub fn projected_field(body: &CheckedTerm) -> Option<(CheckedNodeId, &str)> {
    let CheckedTerm::Application { operation, .. } = body else {
        return None;
    };
    let (declaration, name) = operation.projection_field().ok()??;
    Some((declaration.clone(), name))
}

/// The ordered node ids in a state-clause parameter aggregate.
pub fn parameter_references(term: &CheckedTerm) -> Option<Vec<CheckedNodeId>> {
    let members = aggregate_members(Some(term))?;
    members
        .iter()
        .map(|member| reference(member).cloned())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::unpointed_anchor_members;
    use filament_contract_model::{
        CheckedOperationAnchorBody, CheckedTerm, ExecutionPoint, ExecutionPointName,
    };

    /// Trace: AD-004 L-8.
    #[test]
    fn pointed_operation_anchor_is_not_a_frame_scope() {
        let members = std::array::from_fn(|_| CheckedTerm::aggregate(Vec::new()));
        let point = ExecutionPoint::Pre {
            operation: ExecutionPointName::new("deposit").expect("nonempty point name"),
        };
        let pointed = CheckedTerm::OperationAnchorBody(Box::new(CheckedOperationAnchorBody {
            members: members.clone(),
            execution_point: Some(point),
        }));
        assert!(unpointed_anchor_members(&pointed).is_none());

        let unpointed = CheckedTerm::OperationAnchorBody(Box::new(CheckedOperationAnchorBody {
            members,
            execution_point: None,
        }));
        assert!(unpointed_anchor_members(&unpointed).is_some());
    }

    #[test]
    fn function_oracle_reads_operation_identity_through_core_ir() {
        let source = include_str!("../../../../oracle/src/oracle/function/mod.rs");
        let production = source
            .split_once("\n#[cfg(test)]\nmod tests")
            .expect("function module has an in-file test module")
            .0;
        let has_raw_access = |source: &str| {
            let compact: String = source
                .chars()
                .filter(|character| !character.is_whitespace())
                .collect();
            compact.contains(".get(\"")
                || compact.contains("[\"")
                || compact.contains("Application{operation")
                || compact.contains("serde_json::Value::as_str")
        };
        assert!(!has_raw_access(production));

        let bypass = format!(
            "{production}\nfn raw_identity(op: &serde_json::Value) {{ let _ = op.get(\"identity\"); }}"
        );
        assert!(has_raw_access(&bypass));
    }

    #[test]
    fn frame_generator_uses_typed_graph_and_operation_access() {
        let source = include_str!("../../../../kani-gen/src/kani/generate/frame.rs");
        assert!(!source.contains("serde_json::Value"));
        assert!(!source.contains(".get(\""));
        assert!(!source.contains(".node_tag"));
        assert!(!source.contains(".semantic_form"));
        assert!(!source.contains(".nodes"));
    }

    #[test]
    fn composite_builder_uses_typed_operation_access() {
        let source = include_str!("../../../../replay/src/replay/composite_builder.rs");
        assert!(!source.contains("serde_json::Value"));
        assert!(!source.contains(".get(\""));
    }
}
