//! FR-014-AC-37: admitted V2 Boolean and scalar equality oracles against direct Runtime calls.

#[path = "agreement.rs"]
#[macro_use]
mod support;

mod generated {
    pub use filament_exact_scalar_oracles::*;
    include!(concat!(env!("CARGO_MANIFEST_DIR"), "/names.rs"));
}

use filament_exact::ValueType;
use filament_exact::{Outcome, Refusal};
use filament_semantic_value::declaration::{EqualityOperand, EqualityOperator, TypeEnvironment};
use filament_semantic_value::enumeration::EnumMemberIndex;
use generated::{
    boolean_and, boolean_eq, boolean_implies, boolean_lazy_and, boolean_lazy_or, boolean_ne,
    boolean_not, boolean_or, boolean_short_circuit, integer_eq, integer_ge, integer_gt, integer_le,
    integer_lt, integer_ne, OracleStop,
};
use ix_trace_rs::trace;

fn done(result: Result<Outcome<bool>, OracleStop>) -> Outcome<bool> {
    result.expect("a generated oracle over admitted operands does not stop")
}

#[trace("FR-014-AC-37", "TC-024")]
#[test]
fn boolean_connectives_agree_under_shared_bounds_and_storage() {
    for left in [false, true] {
        agree2! {
            limits: support::rt_side::UNLIMITED,
            setup: {},
            direct: |bounds, storage| evaluate_boolean(BooleanConnective::Not(left), bounds),
            generated: |bounds, storage| done(boolean_not(left, bounds, storage)),
        };
        for right in [false, true] {
            agree2! {
                limits: support::rt_side::UNLIMITED,
                setup: {},
                direct: |bounds, storage| (
                    evaluate_boolean(BooleanConnective::And(left, right), bounds),
                    evaluate_boolean(BooleanConnective::Or(left, right), bounds),
                    evaluate_boolean(BooleanConnective::Implies(left, right), bounds),
                ),
                generated: |bounds, storage| (
                    done(boolean_and(left, right, bounds, storage)),
                    done(boolean_or(left, right, bounds, storage)),
                    done(boolean_implies(left, right, bounds, storage)),
                ),
            };
        }
    }
    for left in [false, true] {
        for right in [
            Outcome::Completed(false),
            Outcome::Completed(true),
            Outcome::Stopped(filament_exact::Stop::Semantic(filament_exact::SemanticStop::Refused(Refusal::CheckedInvariant {
                cause:
                    filament_exact::CheckedInvariantCause::GeneratedDescriptorReconstructionFailed,
            }))),
        ] {
            agree2! {
                limits: support::rt_side::UNLIMITED,
                setup: {},
                direct: |bounds, storage| (
                    evaluate_boolean_short_circuit(ShortCircuitConnective::Implies, left, || right.clone(), bounds, storage),
                    evaluate_boolean_short_circuit(ShortCircuitConnective::And, left, || right.clone(), bounds, storage),
                    evaluate_boolean_short_circuit(ShortCircuitConnective::Or, left, || right.clone(), bounds, storage),
                ),
                generated: |bounds, storage| (
                    done(boolean_short_circuit(left, |_, _| right.clone(), bounds, storage)),
                    done(boolean_lazy_and(left, |_, _| right.clone(), bounds, storage)),
                    done(boolean_lazy_or(left, |_, _| right.clone(), bounds, storage)),
                ),
            };
        }
    }
}

#[trace("FR-014-AC-37", "TC-024")]
#[test]
fn typed_scalar_equalities_agree_under_shared_bounds_and_storage() {
    let environment = TypeEnvironment::default();
    let enum_members = EnumMemberIndex::default();
    let boolean_equal = support::rt_side::unlimited(|bounds, storage| {
        environment.check_equality(
            EqualityOperator::Equal,
            EqualityOperand::typed(ValueType::Boolean),
            EqualityOperand::typed(ValueType::Boolean),
            &enum_members,
            bounds,
            storage,
        )
    })
    .expect("Boolean equality");
    let boolean_not_equal = support::rt_side::unlimited(|bounds, storage| {
        environment.check_equality(
            EqualityOperator::NotEqual,
            EqualityOperand::typed(ValueType::Boolean),
            EqualityOperand::typed(ValueType::Boolean),
            &enum_members,
            bounds,
            storage,
        )
    })
    .expect("Boolean inequality");
    let integer_equal = support::rt_side::unlimited(|bounds, storage| {
        environment.check_equality(
            EqualityOperator::Equal,
            EqualityOperand::typed(ValueType::Integer),
            EqualityOperand::typed(ValueType::Integer),
            &enum_members,
            bounds,
            storage,
        )
    })
    .expect("Integer equality");
    let integer_not_equal = support::rt_side::unlimited(|bounds, storage| {
        environment.check_equality(
            EqualityOperator::NotEqual,
            EqualityOperand::typed(ValueType::Integer),
            EqualityOperand::typed(ValueType::Integer),
            &enum_members,
            bounds,
            storage,
        )
    })
    .expect("Integer inequality");
    for left in [false, true] {
        for right in [false, true] {
            agree2! {
                limits: support::rt_side::UNLIMITED,
                setup: { let (l, r) = (Value::Boolean(left), Value::Boolean(right)); },
                direct: |bounds, storage| (
                    boolean_equal.evaluate(&environment, &l, &r, bounds, storage),
                    boolean_not_equal.evaluate(&environment, &l, &r, bounds, storage),
                ),
                generated: |bounds, storage| (
                    done(boolean_eq(left, right, bounds, storage)),
                    done(boolean_ne(left, right, bounds, storage)),
                ),
            };
        }
    }
    for left in [-1_i64, 0, 1] {
        for right in [-1_i64, 0, 1] {
            agree2! {
                limits: support::rt_side::UNLIMITED,
                setup: {
                    let (l, r) = (Integer::from(left), Integer::from(right));
                    let (lv, rv) = (Value::Integer(Integer::from(left)), Value::Integer(Integer::from(right)));
                },
                direct: |bounds, storage| (
                    integer_equal.evaluate(&environment, &lv, &rv, bounds, storage),
                    integer_not_equal.evaluate(&environment, &lv, &rv, bounds, storage),
                    order_numbers(OrderingOperator::Less, OrderedOperands::Integers(&l, &r), bounds, storage),
                    order_numbers(OrderingOperator::LessOrEqual, OrderedOperands::Integers(&l, &r), bounds, storage),
                    order_numbers(OrderingOperator::Greater, OrderedOperands::Integers(&l, &r), bounds, storage),
                    order_numbers(OrderingOperator::GreaterOrEqual, OrderedOperands::Integers(&l, &r), bounds, storage),
                ),
                generated: |bounds, storage| (
                    done(integer_eq(&l, &r, bounds, storage)),
                    done(integer_ne(&l, &r, bounds, storage)),
                    done(integer_lt(&l, &r, bounds, storage)),
                    done(integer_le(&l, &r, bounds, storage)),
                    done(integer_gt(&l, &r, bounds, storage)),
                    done(integer_ge(&l, &r, bounds, storage)),
                ),
            };
        }
    }
}

/// Short-circuit decisions preserve laziness and return the caller's cancellation Stop.
#[trace("TC-024", "FR-017-AC-42")]
#[test]
fn lazy_connectives_preserve_short_circuit_and_cancel_stop() {
    use std::cell::Cell;
    use support::rt_side::{
        evaluate_boolean_short_circuit, Cancel, CancelCause, ShortCircuitConnective, Stop,
    };

    for (connective, left, expected, should_call) in [
        (ShortCircuitConnective::And, false, false, false),
        (ShortCircuitConnective::And, true, true, true),
        (ShortCircuitConnective::Or, false, true, true),
        (ShortCircuitConnective::Or, true, true, false),
        (ShortCircuitConnective::Implies, false, true, false),
        (ShortCircuitConnective::Implies, true, true, true),
    ] {
        let called = Cell::new(false);
        let outcome =
            support::rt_side::with_owners(support::rt_side::UNLIMITED, |bounds, storage| {
                evaluate_boolean_short_circuit(
                    connective,
                    left,
                    || {
                        called.set(true);
                        Outcome::Completed(true)
                    },
                    bounds,
                    storage,
                )
            });
        assert_eq!(outcome, Outcome::Completed(expected));
        assert_eq!(called.get(), should_call);
    }

    let cancel = Cancel::new();
    cancel.cancel(CancelCause::Requested);
    let bounds = support::rt_side::Bounds::new(support::rt_side::UNLIMITED, cancel);
    let storage =
        support::rt_side::StorageBudget::new(support::rt_side::StorageClass::Workspace, u64::MAX);
    let stopped = evaluate_boolean_short_circuit(
        ShortCircuitConnective::And,
        true,
        || Outcome::Completed(true),
        &bounds,
        &storage,
    );
    assert_eq!(
        stopped,
        Outcome::Stopped(Stop::Cancelled {
            cause: CancelCause::Requested,
        })
    );
}
