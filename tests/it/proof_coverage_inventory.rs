use std::collections::BTreeSet;
use std::fs;
use std::path::Path;

use filament_contract_codegen::proof_coverage::{
    CoverageKind, FSL_PROOF_COVERAGE, ProofTool, ToolCondition,
};
use filament_verification_contracts::operation_catalog::CHECKED_OPERATION_CATALOG_V1;
use serde_json::Value;
use syn::{Item, ItemFn};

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
fn roadmap_tool_conditions_are_structured_on_affected_rows() {
    for row in FSL_PROOF_COVERAGE {
        let expected_tool = match row.tool_condition {
            ToolCondition::IntegerDivisionWidth
            | ToolCondition::DecimalRepresentation
            | ToolCondition::QuantityCarrierMeasurement
            | ToolCondition::CollectionCardinality
            | ToolCondition::OpenMeasurementKaniFirst => Some(ProofTool::Kani),
            ToolCondition::FractionComparisonSize => Some(ProofTool::Verus),
            ToolCondition::Unconditional => None,
        };
        if let Some(expected_tool) = expected_tool {
            assert_eq!(row.tool, expected_tool, "tool condition on {:?}", row.items);
        }
    }

    for (item, condition) in [
        (
            "filament.op.integer.div",
            ToolCondition::IntegerDivisionWidth,
        ),
        (
            "filament.op.integer.rem",
            ToolCondition::IntegerDivisionWidth,
        ),
        (
            "filament.op.integer.mod",
            ToolCondition::IntegerDivisionWidth,
        ),
        (
            "filament.op.rational.eq",
            ToolCondition::FractionComparisonSize,
        ),
        (
            "filament.op.decimal.add",
            ToolCondition::DecimalRepresentation,
        ),
        (
            "filament.op.quantity.add",
            ToolCondition::QuantityCarrierMeasurement,
        ),
        (
            "filament.op.collection.size",
            ToolCondition::CollectionCardinality,
        ),
        (
            "filament.op.ieee.float32.add",
            ToolCondition::OpenMeasurementKaniFirst,
        ),
    ] {
        assert!(
            FSL_PROOF_COVERAGE
                .iter()
                .any(|row| { row.items.contains(&item) && row.tool_condition == condition }),
            "{item} must retain its roadmap tool condition {condition:?}"
        );
    }
}

fn has_test_and_ignore(module_source: &str, test_name: &str) -> bool {
    let Ok(file) = syn::parse_file(module_source) else {
        return false;
    };
    let Some(function) = file.items.iter().find_map(|item| match item {
        Item::Fn(function) if function.sig.ident == test_name => Some(function),
        _ => None,
    }) else {
        return false;
    };
    has_attribute(function, "test") && has_attribute(function, "ignore")
}

fn has_attribute(function: &ItemFn, attribute: &str) -> bool {
    function
        .attrs
        .iter()
        .any(|attr| attr.path().is_ident(attribute))
}

fn module_is_registered(integration_main: &str, module_name: &str) -> bool {
    let Ok(file) = syn::parse_file(integration_main) else {
        return false;
    };
    file.items.iter().any(|item| {
        matches!(item, Item::Mod(module) if module.ident == module_name && module.content.is_none())
    })
}

fn selected_by_kani_lane(module_name: &str, test_name: &str, filters: &[&str]) -> bool {
    let qualified_name = format!("{module_name}::{test_name}");
    filters.iter().any(|filter| qualified_name.contains(filter))
}

#[test]
fn every_claimed_real_kani_harness_is_registered_ignored_and_lane_selected() {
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
        if row.harness.is_some() {
            assert_eq!(
                row.items.len(),
                1,
                "harness evidence must be scoped to one inventory item: {:?}",
                row.items
            );
        }
        for source in row.source.split(';').map(str::trim) {
            assert!(
                root.join(source).is_file(),
                "missing status source {source}"
            );
        }

        let Some(harness) = row.harness else {
            continue;
        };
        assert!(
            module_is_registered(&integration_main, harness.module),
            "{} is named as a harness module but is not registered by tests/it/main.rs",
            harness.module
        );
        let module_path = root.join("tests/it").join(format!("{}.rs", harness.module));
        let module_source = fs::read_to_string(&module_path)
            .unwrap_or_else(|error| panic!("cannot read {}: {error}", module_path.display()));
        assert!(
            has_test_and_ignore(&module_source, harness.test),
            "{}::{} must be an actual #[test] #[ignore] function",
            harness.module,
            harness.test
        );
        assert!(
            selected_by_kani_lane(harness.module, harness.test, &filters),
            "{}::{} is not selected by the real-Kani Makefile lane",
            harness.module,
            harness.test
        );
    }
}

#[test]
fn right_name_without_ignored_lane_registration_is_not_kani_evidence() {
    let module_name = "unselected_test_module";
    let test_name = "tc_025_installed_if_healthy_subject_verifies";
    let source = format!("#[test] #[ignore] fn {test_name}() {{}}\n");
    let filters = ["kani_obligations"];

    assert!(has_test_and_ignore(&source, test_name));
    assert!(!selected_by_kani_lane(module_name, test_name, &filters));
    assert!(
        !(has_test_and_ignore(&source, test_name)
            && selected_by_kani_lane(module_name, test_name, &filters))
    );
}
