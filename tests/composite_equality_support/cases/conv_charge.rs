// SPDX-License-Identifier: AGPL-3.0-or-later
//! Original numeric domains and adverse vectors, with independently admitted source identities.
#[macro_use]
#[path = "../agreement.rs"]
mod support;
#[path = "../authentic_native.rs"]
mod fixture;
#[path = "../codes.rs"]
mod package;
mod generated {
    include!(concat!(env!("CARGO_MANIFEST_DIR"), "/src/lib.rs"));
    include!(concat!(env!("CARGO_MANIFEST_DIR"), "/names.rs"));
}
use ix_trace_rs::trace;

#[trace("FR-018-AC-9", "TC-029")]
#[test]
fn original_charged_conversion_vectors() {
    for (l, r) in [(5_i64, 5_i64), (5, 6)] {
        agree2! {
            limits: UNLIMITED,
            setup: {
                let environment = environment_option();
                let left = Value::Integer(Integer::from(l));
                let right = decimal_value(r);
            },
            direct: |bounds, storage| direct_equality(
                &environment,
                EqualityOperator::Equal,
                operand_converted(
                    corpus_integer_type(),
                    decimal_type(-100, 100, 0, 0),
                ),
                operand_typed(decimal_type(-100, 100, 0, 0)),
                &left,
                &right,
                bounds,
                storage,
            ),
            generated: |bounds, storage| generated::oracle_e_conv_charge_equal( // E_CONV_CHARGE Equal
                &generated::environment_e_conv_charge_equal(Some(support::context()), bounds, storage).expect("same original admitted context"), &left, &right, bounds, storage,
            ),
        };
    }
}
