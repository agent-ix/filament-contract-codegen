// SPDX-License-Identifier: AGPL-3.0-or-later
#![cfg(kani)]
#![allow(unused_parens)]
use filament_exact::*;
fn meter() -> filament_exact::Meter {
    filament_exact::Meter::new(filament_exact::ScalarLimits {
        integer_bits: u64::MAX,
        decimal_digits: u64::MAX,
        scale_expansion: u64::MAX,
        text_input_bytes: u64::MAX,
        text_scalars: u64::MAX,
        normalized_scalars: u64::MAX,
        unit_edges: u64::MAX,
        value_occurrences: u64::MAX,
        work_units: u64::MAX,
        result_units: u64::MAX,
        projection_bytes: u64::MAX,
    })
}
fn composite_meter() -> filament_exact::Meter {
    filament_exact::Meter::new(filament_exact::ScalarLimits {
        integer_bits: 64,
        decimal_digits: 64,
        scale_expansion: 64,
        text_input_bytes: 64,
        text_scalars: 64,
        normalized_scalars: 64,
        unit_edges: 64,
        value_occurrences: 64,
        work_units: 64,
        result_units: 64,
        projection_bytes: 64,
    })
}
fn bounds() -> (i128, i128, NativeIntegerInterval) {
    let lo: i128 = kani::any();
    let hi: i128 = kani::any();
    kani::assume(lo <= hi);
    (lo, hi, NativeIntegerInterval::new(lo, hi).unwrap())
}
fn check(exact: Outcome<NativeInteger>, plain: i128, lo: i128, hi: i128) {
    let exact = std::mem::ManuallyDrop::new(exact);
    let admitted = lo <= plain && plain <= hi;
    let agrees = match &*exact {
        Outcome::Completed(n) => admitted && n.value() == plain,
        Outcome::Refused(Refusal::IntegerOutOfDomain { .. }) => !admitted,
        _ => false,
    };
    assert!(agrees, "machine agrees with Exact");
    kani::cover!(admitted);
    kani::cover!(!admitted);
}

include!(concat!(env!("OUT_DIR"), "/proofs.rs"));

fn truth(exact: Outcome<bool>, plain: bool, invert: bool) {
    let exact = std::mem::ManuallyDrop::new(exact);
    assert!(
        matches!(&*exact,Outcome::Completed(x) if (*x ^ invert) == plain),
        "machine agrees with Exact"
    );
    kani::cover!(plain);
    kani::cover!(!plain);
}

/// The compiler's linked-rule rank mapping, expressed without Rust `Ord`.
fn direct_enum_rank_comparison(
    operator: ComparisonOperator,
    left: NativeEnum,
    right: NativeEnum,
) -> bool {
    if left.declaration() != right.declaration()
        || left.member_count() != right.member_count()
        || left.is_ordered() != right.is_ordered()
    {
        panic!("enum operands must have the same admitted declaration");
    }
    if operator.is_ordering() && !left.is_ordered() {
        panic!("ordering requires an admitted ordered enum");
    }
    let left = left.index();
    let right = right.index();
    match operator {
        ComparisonOperator::Equal => left == right,
        ComparisonOperator::NotEqual => left != right,
        ComparisonOperator::Less => left < right,
        ComparisonOperator::LessOrEqual => left <= right,
        ComparisonOperator::Greater => left > right,
        ComparisonOperator::GreaterOrEqual => left >= right,
    }
}
