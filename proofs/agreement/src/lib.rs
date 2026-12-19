// SPDX-License-Identifier: AGPL-3.0-or-later
#![cfg(kani)]
#![allow(unused_parens)]
use filament_exact::*;
fn value_bounds() -> Bounds {
    Bounds::new(
        ValueLimits {
            integer_bits: 128,
            decimal_digits: 64,
            scale_expansion: 64,
            text_input_bytes: 64,
            text_scalars: 64,
            normalized_scalars: 64,
            unit_edges: 64,
            value_occurrences: 64,
        },
        Cancel::new(),
    )
}

fn storage() -> StorageBudget {
    StorageBudget::new(StorageClass::Workspace, 16 * 1024 * 1024)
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
        Outcome::Stopped(Stop::Semantic(SemanticStop::Refused(Refusal::IntegerOutOfDomain {
            ..
        }))) => !admitted,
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
