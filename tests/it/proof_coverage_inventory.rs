use std::collections::BTreeSet;
use std::fs;
use std::path::Path;

use filament_contract_codegen::proof_coverage::{CoverageKind, FSL_PROOF_COVERAGE};
use filament_verification_contracts::operation_catalog::CHECKED_OPERATION_CATALOG_V1;
use serde_json::Value;

#[test]
fn proof_coverage_inventory_matches_the_pinned_operation_catalog() {
    let catalog: Value = serde_json::from_str(CHECKED_OPERATION_CATALOG_V1)
        .expect("the pinned operation catalog is valid JSON");
    let catalog_operations: BTreeSet<&str> = catalog["operations"]
        .as_array()
        .expect("the catalog has an operations array")
        .iter()
        .map(|entry| {
            entry["identity"]
                .as_str()
                .expect("every catalog operation has an identity")
        })
        .collect();

    let mut inventory_operations = BTreeSet::new();
    for row in FSL_PROOF_COVERAGE
        .iter()
        .filter(|row| row.kind == CoverageKind::Operation)
    {
        for operation in row.items {
            assert!(
                inventory_operations.insert(*operation),
                "operation {operation} appears more than once in the proof inventory"
            );
        }
    }

    assert_eq!(
        inventory_operations, catalog_operations,
        "the proof inventory must enumerate every operation in the pinned catalog exactly once"
    );
    assert!(
        FSL_PROOF_COVERAGE
            .iter()
            .any(|row| row.kind == CoverageKind::ClauseKind)
    );
    assert!(
        FSL_PROOF_COVERAGE
            .iter()
            .any(|row| row.kind == CoverageKind::ValueType)
    );
}

#[test]
fn every_claimed_real_kani_harness_is_registered_and_exists_in_rust_source() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let integration_main = fs::read_to_string(root.join("tests/it/main.rs"))
        .expect("the integration test module list is readable");
    let makefile = fs::read_to_string(root.join("Makefile")).expect("the Kani lane is readable");
    let kani_filters = makefile
        .lines()
        .find_map(|line| line.strip_prefix("KANI_FILTERS := "))
        .expect("the Makefile declares the Kani lane");
    let filters: Vec<&str> = kani_filters.split_whitespace().collect();

    for row in FSL_PROOF_COVERAGE {
        for source in row.source.split(';').map(str::trim) {
            assert!(
                root.join(source).is_file(),
                "missing status source {source}"
            );
        }

        let Some(harness) = row.harness else {
            continue;
        };
        let module_declaration = format!("mod {};", harness.module);
        assert!(
            integration_main.contains(&module_declaration),
            "{} is named as a harness module but is not registered by tests/it/main.rs",
            harness.module
        );
        let module_path = root.join("tests/it").join(format!("{}.rs", harness.module));
        let module_source = fs::read_to_string(&module_path)
            .unwrap_or_else(|error| panic!("cannot read {}: {error}", module_path.display()));
        let function = format!("fn {}(", harness.test);
        assert!(
            module_source.contains(&function),
            "{}::{} is named as a harness but the Rust test function is absent",
            harness.module,
            harness.test
        );
        assert!(
            filters
                .iter()
                .any(|filter| harness.module.contains(filter) || harness.test.contains(filter)),
            "{}::{} is not selected by the real-Kani Makefile lane",
            harness.module,
            harness.test
        );
    }
}
