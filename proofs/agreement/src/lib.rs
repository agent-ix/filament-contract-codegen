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
#[kani::proof]
fn mul() {
    let x: i64 = kani::any();
    let y: i64 = kani::any();
    kani::assume(x.checked_mul(y).is_some());
    let (lo, hi, domain) = bounds();
    let (a, b) = (i128::from(x), i128::from(y));
    let exact = evaluate_native_integer_multiply_i64(
        NativeInteger::new(a),
        NativeInteger::new(b),
        Some(domain),
        &mut meter(),
    )
    .unwrap();
    check(exact, plain_mul(a, b), lo, hi);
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
