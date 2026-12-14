//! Shared test-only identities for Kani obligation fixtures.

/// The producer identity a V2 clause claim carries for `clause`.
pub fn clause_obligation(
    package: &filament_contract_model::CheckedPackageV2,
    clause: &filament_contract_model::CheckedNodeId,
) -> fsl_package::ObligationIdentity {
    let node = package
        .structural_key(clause)
        .and_then(|id| fsl_package::wire_id::structural_key(id).ok())
        .expect("admitted clause node has a structural key");
    fsl_package::ObligationIdentity::new(node, None, 0)
}

/// A producer identity for fixtures that do not exercise the binding itself.
pub fn fixture_obligation() -> fsl_package::ObligationIdentity {
    let node = filament_exact::NodeKey::new(
        "fixture",
        vec![filament_exact::PathSegment::Text("clause".to_owned())],
        0,
    )
    .expect("fixture node");
    fsl_package::ObligationIdentity::new(node, None, 0)
}
