//! Shared test-only identities for Kani obligation fixtures.

/// The producer identity a V2 clause claim carries for `clause`.
pub fn clause_obligation(
    package: &filament_contract_model::CheckedPackageV2,
    clause: &filament_contract_model::CheckedNodeId,
    bounds: &filament_exact::Bounds,
    storage: &filament_exact::StorageBudget,
) -> fsl_package::ObligationIdentity {
    let node = package
        .structural_key(clause)
        .and_then(|id| fsl_package::wire_id::structural_key(id, bounds, storage).ok())
        .expect("admitted clause node has a structural key");
    fsl_package::ObligationIdentity::new(node, None, 0)
}

/// A producer identity for fixtures that do not exercise the binding itself.
pub fn fixture_obligation() -> fsl_package::ObligationIdentity {
    let node: filament_exact::NodeKey = serde_json::from_value(serde_json::json!({
        "package": "fixture",
        "path": ["clause"],
        "ordinal": 0,
    }))
    .expect("fixture node");
    fsl_package::ObligationIdentity::new(node, None, 0)
}
