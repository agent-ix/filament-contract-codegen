//! A matching V2 clause claim for tests that do not exercise FR-015-AC-48 themselves.

use filament_contract_codegen::{
    KaniObligationRequest, ObligationDisposition, ObligationItem, ObligationKind,
    RequirementOccurrence, UnsupportedObligation, V2ClauseObligationClaim,
    V2ClauseObligationRecord, negotiate_kani_obligations,
};
use filament_contract_model::{
    CheckedNodeId, CheckedNodePathSegment, CheckedPackageV2, CheckedTerm,
};
use filament_exact::{NodeKey, PathSegment};
use fsl_package::ObligationIdentity;

/// The key CG's resolver yields for `clause`: the package's structural key for the node,
/// rebuilt as a `NodeKey` (FR-015-AC-135). Fixtures that are not exercising the binding use it.
pub fn resolved_key(package: &CheckedPackageV2, clause: &CheckedNodeId) -> NodeKey {
    let bounds = filament_exact::Bounds::new(
        filament_contract_codegen::kani::abi::SCALAR_HARNESS_LIMITS,
        filament_exact::Cancel::new(),
    );
    let storage =
        filament_exact::StorageBudget::new(filament_exact::StorageClass::Workspace, 1 << 20);
    node_key(
        package
            .structural_key(clause)
            .expect("admitted clause node has a structural key"),
        &bounds,
        &storage,
    )
}

fn node_key(
    id: &CheckedNodeId,
    bounds: &filament_exact::Bounds,
    storage: &filament_exact::StorageBudget,
) -> NodeKey {
    let path = id
        .path
        .iter()
        .map(|segment| match segment {
            CheckedNodePathSegment::Name(name) => PathSegment::Text(name.to_string()),
            CheckedNodePathSegment::Node(child) => {
                PathSegment::Node(node_key(child, bounds, storage))
            }
            other => PathSegment::Text(format!("{other:?}")),
        })
        .collect();
    NodeKey::construct(id.package.to_string(), path, id.ordinal, bounds, storage)
        .expect("admitted structural key")
}

/// The clause's claim at ordinal 0, probed alone.
pub fn claim_for(package: &CheckedPackageV2, clause: &CheckedNodeId) -> V2ClauseObligationClaim {
    claims_for(package, std::slice::from_ref(clause)).remove(0)
}

/// Claims at ordinal 0 for `clauses`: each one's true occurrence and kind, with parameters and
/// state reads read back from the generator's refusal when it names them. The clauses are probed
/// in one request so that a postcondition sees its sibling preconditions.
pub fn claims_for(
    package: &CheckedPackageV2,
    clauses: &[CheckedNodeId],
) -> Vec<V2ClauseObligationClaim> {
    let mut claims = clauses
        .iter()
        .map(|clause| bare_claim(package, clause))
        .collect::<Vec<_>>();
    // A refused sibling masks its postcondition's own refusal, so settle to a fixed point.
    for _ in 0..4 {
        let items = clauses
            .iter()
            .zip(&claims)
            .map(|(clause, claim)| ObligationItem::V2Clause {
                package,
                clause,
                claim,
                link: None,
                dependencies: None,
            })
            .collect::<Vec<_>>();
        let outcome = negotiate_kani_obligations(
            crate::generation_context::generation_context!(),
            &KaniObligationRequest {
                ceilings: super::proof_ceilings::proof_ceilings(),
                items: &items,
                unwind: filament_contract_codegen::kani::abi::KaniUnwind::Explicit(8),
            },
        );
        let selected = outcome.ok().map(|outcome| {
            outcome
                .records()
                .iter()
                .map(|record| match &record.disposition {
                    ObligationDisposition::Unsupported {
                        reason:
                            UnsupportedObligation::V2ClauseClaimMismatch {
                                selected: Some(selected),
                                ..
                            },
                    } => Some(selected.clone()),
                    _ => None,
                })
                .collect::<Vec<_>>()
        });
        for (claim, selected) in claims.iter_mut().zip(selected.into_iter().flatten()) {
            if let Some(selected) = selected {
                claim.record.parameters = selected.parameters;
                claim.record.state_reads = selected.state_reads;
            }
        }
    }
    claims
}

fn bare_claim(package: &CheckedPackageV2, clause: &CheckedNodeId) -> V2ClauseObligationClaim {
    let entry = package
        .source_map()
        .iter()
        .find(|entry| &entry.node_id == clause);
    let occurrence = entry.map_or_else(
        || RequirementOccurrence {
            node_id: clause.clone(),
            role: filament_contract_model::CheckedOccurrenceRole::Expression,
            ordinal: 0,
        },
        |entry| RequirementOccurrence {
            node_id: entry.node_id.clone(),
            role: entry.role.clone(),
            ordinal: entry.ordinal,
        },
    );
    let kind = match package.term(clause) {
        Some(CheckedTerm::Application { operation, .. }) => {
            match operation.state_clause_kind().ok().flatten() {
                Some(filament_contract_model::StateClauseKind::Postcondition) => {
                    ObligationKind::Postcondition
                }
                Some(filament_contract_model::StateClauseKind::Invariant) => {
                    ObligationKind::Invariant
                }
                _ => ObligationKind::Precondition,
            }
        }
        _ => ObligationKind::Precondition,
    };
    V2ClauseObligationClaim {
        obligation: ObligationIdentity::new(resolved_key(package, clause), None, 0),
        record: V2ClauseObligationRecord {
            occurrence,
            kind,
            parameters: Vec::new(),
            state_reads: Vec::new(),
        },
    }
}
