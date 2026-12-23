// SPDX-License-Identifier: AGPL-3.0-or-later
//! Execute the generated inline-literal equality oracle against direct runtime equality.

mod generated {
    include!(concat!(env!("CARGO_MANIFEST_DIR"), "/src/lib.rs"));
    include!(concat!(env!("CARGO_MANIFEST_DIR"), "/names.rs"));
}

use filament_exact::{
    Bounds, Cancel, Integer, Outcome, StorageBudget, StorageClass, Value, ValueLimits, ValueType,
};
use filament_semantic_value::declaration::{EqualityOperand, EqualityOperator, TypeEnvironment};

const LIMITS: ValueLimits = ValueLimits {
    integer_bits: u64::MAX,
    decimal_digits: u64::MAX,
    scale_expansion: u64::MAX,
    text_input_bytes: u64::MAX,
    text_scalars: u64::MAX,
    normalized_scalars: u64::MAX,
    unit_edges: u64::MAX,
    value_occurrences: u64::MAX,
};

#[ix_trace_rs::trace("FR-018-AC-47", "TC-029")]
#[test]
fn generated_integer_equality_values_match_direct_runtime() {
    let environment = TypeEnvironment::default();
    let checked = environment
        .check_equality(
            EqualityOperator::Equal,
            EqualityOperand::typed(ValueType::Integer),
            EqualityOperand::typed(ValueType::Integer),
            &Default::default(),
            &Bounds::new(LIMITS, Cancel::new()),
            &StorageBudget::new(StorageClass::Workspace, u64::MAX),
        )
        .expect("direct runtime admits Integer equality");
    let prepared = generated::environment_literal_equal(
        None,
        &Bounds::new(LIMITS, Cancel::new()),
        &StorageBudget::new(StorageClass::Workspace, u64::MAX),
    )
    .expect("generated Integer environment needs no nominal context");
    for (left, right, expected) in [(2_i64, 2_i64, true), (2, 3, false), (3, 2, false)] {
        let left = Value::Integer(Integer::from(left));
        let right = Value::Integer(Integer::from(right));
        let actual_bounds = Bounds::new(LIMITS, Cancel::new());
        let actual_storage = StorageBudget::new(StorageClass::Workspace, u64::MAX);
        let actual = generated::oracle_literal_equal(
            &prepared,
            &left,
            &right,
            &actual_bounds,
            &actual_storage,
        );
        let direct_bounds = Bounds::new(LIMITS, Cancel::new());
        let direct_storage = StorageBudget::new(StorageClass::Workspace, u64::MAX);
        let direct = checked.evaluate(&environment, &left, &right, &direct_bounds, &direct_storage);
        assert_eq!(actual, direct, "generated and direct equality must agree");
        assert_eq!(actual, Outcome::Completed(expected));
    }
}
