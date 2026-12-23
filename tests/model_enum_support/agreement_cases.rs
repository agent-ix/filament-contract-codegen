// SPDX-License-Identifier: AGPL-3.0-or-later
//! Generated functions execute against original selected model member identities.

mod fixture;
mod generated {
    include!(concat!(env!("CARGO_MANIFEST_DIR"), "/names.rs"));
}

use filament_exact::{Bounds, Cancel, ComparisonOperator, Outcome, StorageBudget, StorageClass};
use filament_semantic_value::enumeration::{compare_enum, EnumValue};

type Compare = fn(
    &EnumValue,
    &EnumValue,
    &Bounds,
    &StorageBudget,
) -> Result<Outcome<bool>, filament_exact_scalar_oracles::OracleStop>;

#[ix_trace_rs::trace("TC-024", "FR-014-AC-2")]
#[ix_trace_rs::trace("TC-024", "FR-014-AC-6")]
#[test]
fn original_red_green_truth_table_agrees_with_bounded_owner() {
    let (compiled, package) = fixture::compile(
        include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/colors.native")),
        include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/colors.json")),
    );
    let values = fixture::colors(&compiled, &package);
    let red = &values["Red"];
    let green = &values["Green"];
    let cases: [(Compare, ComparisonOperator, &EnumValue, bool); 4] = [
        (
            generated::redEqualsRed,
            ComparisonOperator::Equal,
            red,
            true,
        ),
        (
            generated::redEqualsGreen,
            ComparisonOperator::Equal,
            green,
            false,
        ),
        (
            generated::redDiffersFromRed,
            ComparisonOperator::NotEqual,
            red,
            false,
        ),
        (
            generated::redDiffersFromGreen,
            ComparisonOperator::NotEqual,
            green,
            true,
        ),
    ];
    for (oracle, operator, right, expected) in cases {
        let direct_bounds = Bounds::new(
            fsl_foundation::setting::default_value_limits(),
            Cancel::new(),
        );
        let direct_storage = StorageBudget::new(StorageClass::Workspace, 1 << 20);
        let direct = compare_enum(operator, red, right, &direct_bounds, &direct_storage)
            .expect("the genuine members belong to the same unordered model enum");
        let generated_bounds = Bounds::new(
            fsl_foundation::setting::default_value_limits(),
            Cancel::new(),
        );
        let generated_storage = StorageBudget::new(StorageClass::Workspace, 1 << 20);
        let actual = oracle(red, right, &generated_bounds, &generated_storage)
            .expect("a genuine model member is a valid generated input");
        assert_eq!(
            actual,
            Outcome::Completed(expected),
            "the authored truth arm"
        );
        assert_eq!(actual, direct, "complete bounded outcome");
    }
}
