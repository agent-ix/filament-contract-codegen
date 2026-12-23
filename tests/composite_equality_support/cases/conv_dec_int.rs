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

#[trace("FR-018-AC-2", "TC-029")]
#[test]
fn original_conv_dec_int_vectors() {
    // Decimal[-100, 100; 0, 0] -> Integer.
    for (l, r) in [(5_i64, 5_i64), (5, 6)] {
        agree2! {
            limits: UNLIMITED,
            setup: {
                let environment = environment_option();
                let left = decimal_value(l);
                let right = Value::Integer(Integer::from(r));
            },
            direct: |bounds, storage| direct_equality(
                &environment,
                EqualityOperator::Equal,
                operand_converted(
                    decimal_type(-100, 100, 0, 0),
                    ValueType::Integer,
                ),
                operand_typed(ValueType::Integer),
                &left,
                &right,
                bounds,
                storage,
            ),
            generated: |bounds, storage| generated::oracle_e_conv_dec_int_equal( // E_CONV_DEC_INT Equal
                &generated::environment_e_conv_dec_int_equal(Some(support::context()), bounds, storage).expect("same original admitted context"), &left, &right, bounds, storage,
            ),
        };
    }
}
