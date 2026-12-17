use std::collections::BTreeSet;
use std::fs;
use std::path::Path;

use filament_contract_codegen::proof_coverage::{
    CoverageKind, ProofTool, ToolCondition, FSL_PROOF_COVERAGE,
};
use filament_verification_contracts::operation_catalog::CHECKED_OPERATION_CATALOG_V1;
use serde_json::Value;
use syn::{parse::Parser, punctuated::Punctuated, Attribute, Item, ItemFn, Meta, Token};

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
    let mut inventory_items = BTreeSet::new();
    for row in FSL_PROOF_COVERAGE {
        for item in row.items {
            assert!(
                inventory_items.insert((row.kind, *item)),
                "{:?} item {item} appears more than once in the proof inventory",
                row.kind
            );
        }
    }
    assert!(FSL_PROOF_COVERAGE
        .iter()
        .any(|row| row.kind == CoverageKind::ClauseKind));
    assert!(FSL_PROOF_COVERAGE
        .iter()
        .any(|row| row.kind == CoverageKind::ValueType));
}

#[test]
fn proof_coverage_inventory_has_roadmap_tool_conditions() {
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

fn has_test_and_ignore(module_source: &str, test_name: &str) -> Result<bool, String> {
    let file = syn::parse_file(module_source).map_err(|error| error.to_string())?;
    if !cfg_attributes_are_active(&file.attrs)? {
        return Ok(false);
    }
    let Some(function) = file.items.iter().find_map(|item| match item {
        Item::Fn(function) if function.sig.ident == test_name => Some(function),
        _ => None,
    }) else {
        return Ok(false);
    };
    Ok(has_attribute(function, "test")
        && has_attribute(function, "ignore")
        && cfg_attributes_are_active(&function.attrs)?)
}

fn has_attribute(function: &ItemFn, attribute: &str) -> bool {
    function
        .attrs
        .iter()
        .any(|attr| attr.path().is_ident(attribute))
}

fn module_is_registered(integration_main: &str, module_name: &str) -> Result<bool, String> {
    let file = syn::parse_file(integration_main).map_err(|error| error.to_string())?;
    if !cfg_attributes_are_active(&file.attrs)? {
        return Ok(false);
    }
    let Some(module) = file.items.iter().find_map(|item| match item {
        Item::Mod(module) if module.ident == module_name => Some(module),
        _ => None,
    }) else {
        return Ok(false);
    };
    if module
        .attrs
        .iter()
        .any(|attribute| attribute.path().is_ident("path"))
    {
        return Err("#[path] module overrides are unsupported for harness registration".to_owned());
    }
    Ok(module.content.is_none() && cfg_attributes_are_active(&module.attrs)?)
}

fn cfg_attributes_are_active(attributes: &[Attribute]) -> Result<bool, String> {
    for attribute in attributes {
        if attribute.path().is_ident("cfg_attr") {
            return Err("cfg_attr is unsupported for harness registration".to_owned());
        }
        if attribute.path().is_ident("cfg") {
            let condition = attribute
                .parse_args::<Meta>()
                .map_err(|error| format!("cannot parse cfg condition: {error}"))?;
            if !cfg_condition_is_active(&condition)? {
                return Ok(false);
            }
        }
    }
    Ok(true)
}

fn cfg_condition_is_active(condition: &Meta) -> Result<bool, String> {
    match condition {
        Meta::Path(path) if path.is_ident("test") => Ok(true),
        Meta::Path(path) if path.is_ident("unix") => Ok(cfg!(unix)),
        Meta::Path(path) if path.is_ident("windows") => Ok(cfg!(windows)),
        Meta::Path(path) if path.is_ident("debug_assertions") => Ok(cfg!(debug_assertions)),
        Meta::NameValue(value) if value.path.is_ident("target_os") => {
            let expected = value_string(&value.value)?;
            Ok(expected == std::env::consts::OS)
        }
        Meta::NameValue(value) if value.path.is_ident("target_arch") => {
            let expected = value_string(&value.value)?;
            Ok(expected == std::env::consts::ARCH)
        }
        Meta::NameValue(value) if value.path.is_ident("target_endian") => {
            let expected = value_string(&value.value)?;
            Ok(expected
                == if cfg!(target_endian = "little") {
                    "little"
                } else {
                    "big"
                })
        }
        Meta::NameValue(value) if value.path.is_ident("target_pointer_width") => {
            let expected = value_string(&value.value)?;
            Ok(expected
                == if cfg!(target_pointer_width = "64") {
                    "64"
                } else if cfg!(target_pointer_width = "32") {
                    "32"
                } else {
                    "16"
                })
        }
        Meta::NameValue(value) if value.path.is_ident("target_family") => {
            let expected = value_string(&value.value)?;
            Ok(match expected.as_str() {
                "unix" => cfg!(target_family = "unix"),
                "windows" => cfg!(target_family = "windows"),
                _ => return Err(format!("unsupported target_family cfg value: {expected}")),
            })
        }
        Meta::List(list) if list.path.is_ident("all") => {
            let conditions = parse_cfg_list(list)?;
            conditions.iter().try_fold(true, |active, condition| {
                if active {
                    cfg_condition_is_active(condition)
                } else {
                    Ok(false)
                }
            })
        }
        Meta::List(list) if list.path.is_ident("any") => {
            let conditions = parse_cfg_list(list)?;
            let mut active = false;
            for condition in &conditions {
                if cfg_condition_is_active(condition)? {
                    active = true;
                    break;
                }
            }
            Ok(active)
        }
        Meta::List(list) if list.path.is_ident("not") => {
            let conditions = parse_cfg_list(list)?;
            if conditions.len() != 1 {
                return Err("not cfg must contain exactly one condition".to_owned());
            }
            Ok(!cfg_condition_is_active(&conditions[0])?)
        }
        _ => Err("unsupported cfg condition".to_owned()),
    }
}

fn parse_cfg_list(list: &syn::MetaList) -> Result<Punctuated<Meta, Token![,]>, String> {
    Punctuated::<Meta, Token![,]>::parse_terminated
        .parse2(list.tokens.clone())
        .map_err(|error| format!("cannot parse nested cfg condition: {error}"))
}

fn value_string(expression: &syn::Expr) -> Result<String, String> {
    match expression {
        syn::Expr::Lit(value) => match &value.lit {
            syn::Lit::Str(value) => Ok(value.value()),
            _ => Err("cfg value must be a string literal".to_owned()),
        },
        _ => Err("cfg value must be a string literal".to_owned()),
    }
}

fn selected_by_kani_lane(module_name: &str, test_name: &str, filters: &[&str]) -> bool {
    let qualified_name = format!("{module_name}::{test_name}");
    filters.iter().any(|filter| qualified_name.contains(filter))
}

#[test]
fn proof_coverage_inventory_validates_claimed_harnesses() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let integration_main = fs::read_to_string(root.join("tests/it/main.rs"))
        .expect("the integration test module list is readable");
    let makefile = fs::read_to_string(root.join("Makefile")).expect("the Kani lane is readable");
    let kani_filters = makefile
        .lines()
        .find_map(|line| line.strip_prefix("KANI_FILTERS := "))
        .expect("the Makefile declares the Kani lane");
    let filters: Vec<&str> = kani_filters.split_whitespace().collect();
    let kani_test = makefile
        .lines()
        .find_map(|line| line.strip_prefix("KANI_TEST := "))
        .expect("the Makefile declares the installed-Kani command");
    assert!(kani_test.contains("--test it"));
    assert!(kani_test.contains("--ignored"));
    assert!(kani_test.contains("$(KANI_FILTERS)"));
    let kani_recipe = makefile
        .split_once("\nkani:\n")
        .map(|(_, recipe)| recipe.lines().next().unwrap_or_default())
        .expect("the Makefile declares the kani target");
    assert!(kani_recipe.contains("$(KANI_TEST)"));

    let verus_lib = fs::read_to_string(root.join("crates/verus-gen/src/lib.rs"))
        .expect("the Verus crate root is readable");
    let verus_tests = fs::read_to_string(root.join("crates/verus-gen/src/tests.rs"))
        .expect("the Verus unit-test module is readable");
    let verus_source_path = "crates/verus-gen/src/tests/proof.rs";
    let verus_proof = fs::read_to_string(root.join(verus_source_path))
        .expect("the real Verus proof tests are readable");
    assert!(verus_proof.contains("CODEGEN_TEST_VERUS"));

    for row in FSL_PROOF_COVERAGE {
        assert!(
            row.kani_status.is_some(),
            "missing Kani status for {:?}",
            row.items
        );
        assert!(
            row.verus_status.is_some(),
            "missing Verus status for {:?}",
            row.items
        );
        match row.tool {
            ProofTool::Kani => assert!(
                row.kani_status.is_some(),
                "selected Kani status missing for {:?}",
                row.items
            ),
            ProofTool::Verus => assert!(
                row.verus_status.is_some(),
                "selected Verus status missing for {:?}",
                row.items
            ),
            ProofTool::Neither => {}
        }
        if row.kani_harness.is_some() {
            assert_eq!(
                row.items.len(),
                1,
                "harness evidence must be scoped to one inventory item: {:?}",
                row.items
            );
        }
        for source in row.kani_source.split(';').map(str::trim) {
            assert!(
                root.join(source).is_file(),
                "missing Kani status source {source}"
            );
        }
        for source in row.verus_source.split(';').map(str::trim) {
            assert!(
                root.join(source).is_file(),
                "missing Verus status source {source}"
            );
        }

        if let Some(harness) = row.kani_harness {
            assert!(
                module_is_registered(&integration_main, harness.module).unwrap_or_else(
                    |error| panic!(
                        "unsupported registration attributes on Kani module {}: {error}",
                        harness.module
                    )
                ),
                "{} is named as a Kani harness module but is not registered by tests/it/main.rs",
                harness.module
            );
            let module_path = root.join("tests/it").join(format!("{}.rs", harness.module));
            let module_source = fs::read_to_string(&module_path)
                .unwrap_or_else(|error| panic!("cannot read {}: {error}", module_path.display()));
            assert!(
                has_test_and_ignore(&module_source, harness.test).unwrap_or_else(|error| {
                    panic!(
                        "unsupported cfg on Kani test {}::{}: {error}",
                        harness.module, harness.test
                    )
                }),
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

        if let Some(harness) = row.verus_harness {
            assert!(module_is_registered(&verus_lib, "tests").unwrap());
            assert!(module_is_registered(&verus_tests, "proof").unwrap());
            assert_eq!(harness.source, verus_source_path);
            assert!(
                has_test_and_ignore(&verus_proof, harness.test).unwrap_or_else(|error| {
                    panic!("unsupported cfg on Verus test {}: {error}", harness.test)
                }),
                "{} must be an actual registered #[test] #[ignore] Verus proof",
                harness.test
            );
        }
    }
}

#[test]
fn right_name_without_ignored_lane_registration_is_not_kani_evidence() {
    let module_name = "unselected_test_module";
    let test_name = "tc_025_installed_if_healthy_subject_verifies";
    let source = format!("#[cfg(test)] #[test] #[ignore] fn {test_name}() {{}}\n");
    let filters = ["kani_obligations"];

    assert!(has_test_and_ignore(&source, test_name).unwrap());
    assert!(!selected_by_kani_lane(module_name, test_name, &filters));
    assert!(
        !(has_test_and_ignore(&source, test_name).unwrap()
            && selected_by_kani_lane(module_name, test_name, &filters))
    );
}

#[test]
fn disabled_cfg_and_path_overrides_are_not_kani_evidence() {
    let module_name = "kani_obligations_v2_control";
    let test_name = "tc_025_installed_if_healthy_subject_verifies";
    let filters = ["kani_obligations"];

    assert!(selected_by_kani_lane(module_name, test_name, &filters));
    let active_module = format!("mod {module_name};\n");
    assert!(module_is_registered(&active_module, module_name).unwrap());
    let active_function = format!("#[cfg(test)] #[test] #[ignore] fn {test_name}() {{}}\n");
    assert!(has_test_and_ignore(&active_function, test_name).unwrap());

    let outer_disabled_module = format!("#[cfg(any())] mod {module_name};\n");
    assert!(selected_by_kani_lane(module_name, test_name, &filters));
    assert!(!module_is_registered(&outer_disabled_module, module_name).unwrap());

    let function_cfg_disabled = format!("#[cfg(any())] #[test] #[ignore] fn {test_name}() {{}}\n");
    assert!(selected_by_kani_lane(module_name, test_name, &filters));
    assert!(!has_test_and_ignore(&function_cfg_disabled, test_name).unwrap());

    let inner_cfg_disabled = format!("#![cfg(any())]\n#[test] #[ignore] fn {test_name}() {{}}\n");
    assert!(selected_by_kani_lane(module_name, test_name, &filters));
    assert!(module_is_registered(&active_module, module_name).unwrap());
    assert!(!has_test_and_ignore(&inner_cfg_disabled, test_name).unwrap());

    let unsupported_function =
        format!("#[cfg(feature = \"kani\")] #[test] #[ignore] fn {test_name}() {{}}\n");
    assert!(has_test_and_ignore(&unsupported_function, test_name).is_err());
    let unsupported_module = format!("#[cfg(feature = \"kani\")] mod {module_name};\n");
    assert!(module_is_registered(&unsupported_module, module_name).is_err());

    let path_override = format!("#[path = \"different.rs\"] mod {module_name};\n");
    assert!(selected_by_kani_lane(module_name, test_name, &filters));
    assert!(module_is_registered(&path_override, module_name).is_err());

    let active_test_module = format!("#[cfg(test)] mod {module_name};\n");
    assert!(module_is_registered(&active_test_module, module_name).unwrap());
}

#[test]
fn proof_coverage_inventory_rejects_verus_leaf_under_disabled_intermediate_file() {
    let verus_crate_root = "mod tests;\n";
    let disabled_tests_file = "#![cfg(any())]\nmod proof;\n";
    let test_name = "real_verus_proves_unit_withdrawal_and_rejects_body_and_translation_mutants";
    let proof_file = format!("#[test] #[ignore] fn {test_name}() {{}}\n");

    assert!(module_is_registered(verus_crate_root, "tests").unwrap());
    assert!(!module_is_registered(disabled_tests_file, "proof").unwrap());
    assert!(has_test_and_ignore(&proof_file, test_name).unwrap());
    assert!(
        !(module_is_registered(verus_crate_root, "tests").unwrap()
            && module_is_registered(disabled_tests_file, "proof").unwrap()
            && has_test_and_ignore(&proof_file, test_name).unwrap()),
        "the Verus proof leaf is not evidence when an intermediate module file is cfg-disabled"
    );
}
