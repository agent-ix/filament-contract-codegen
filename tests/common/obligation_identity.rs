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
    let bounds = filament_exact::Bounds::new(
        filament_exact::ValueLimits {
            integer_bits: 4096,
            decimal_digits: 4096,
            scale_expansion: 4096,
            text_input_bytes: 1 << 20,
            text_scalars: 1 << 20,
            normalized_scalars: 1 << 20,
            unit_edges: 1 << 20,
            value_occurrences: 1 << 20,
        },
        filament_exact::Cancel::new(),
    );
    let storage =
        filament_exact::StorageBudget::new(filament_exact::StorageClass::Workspace, 1 << 20);
    let node = filament_exact::NodeKey::construct(
        "fixture".to_owned(),
        vec![filament_exact::PathSegment::Text("clause".to_owned())],
        0,
        &bounds,
        &storage,
    )
    .expect("fixture node");
    fsl_package::ObligationIdentity::new(node, None, 0)
}
