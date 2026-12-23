//! Generated conversions over reader-admitted compound quantity forms.

#[path = "agreement.rs"]
#[macro_use]
mod support;

mod generated {
    pub use filament_exact_scalar_oracles::*;
    include!(concat!(env!("CARGO_MANIFEST_DIR"), "/names.rs"));
}

use filament_exact::{Bounds, IllTyped, Integer, Outcome, Quantity, StorageBudget};
use filament_semantic_value::quantity::{IdentifiedUnit, UnitQuantity};
use generated::{
    compound_chain, compound_source, compound_target, quantity_product, quantity_square, OracleStop,
};
use ix_trace_rs::trace;
use support::rt_side::{form, unlimited, IDENTITY_LIMITS};

fn typed(result: Result<Outcome<Quantity>, OracleStop>) -> Result<Outcome<Quantity>, IllTyped> {
    result.map_err(|stop| match stop {
        OracleStop::IllTyped(cause) => cause,
        other => panic!("unexpected generated stop: {other:?}"),
    })
}

fn direct(
    source: UnitQuantity<'_>,
    target: &IdentifiedUnit,
    bounds: &Bounds,
    storage: &StorageBudget,
) -> Result<Outcome<Quantity>, IllTyped> {
    use filament_semantic_value::quantity::{convert_quantity, ConvertedValue, QuantityTarget};

    convert_quantity(
        source,
        target.unit(),
        &QuantityTarget::Exact,
        bounds,
        storage,
    )
    .map(|outcome| match outcome {
        Outcome::Completed(converted) => {
            let ConvertedValue::Exact(value) = converted.value() else {
                panic!("exact conversion returned a rounded value")
            };
            Outcome::Completed(Quantity::new(
                support::rt_side::copy_rational(value),
                target.id(),
            ))
        }
        Outcome::Stopped(reason) => Outcome::Stopped(reason),
    })
}

fn compound_unit(fixture: &support::rt_side::Fixture, terms: &[(&str, i64)]) -> IdentifiedUnit {
    use filament_semantic_value::quantity::{result_unit, QuantityUnit, UnitOperation};

    fn combine(
        operation: UnitOperation,
        left: &QuantityUnit,
        right: &QuantityUnit,
    ) -> QuantityUnit {
        unlimited(|b, s| result_unit(operation, left, right, b, s).unwrap()).expect("compound term")
    }

    let metre = fixture.unit("m");
    let mut unit = combine(UnitOperation::Divide, metre.unit(), metre.unit());
    for (name, exponent) in terms {
        let operand = fixture.unit(name);
        let operation = if *exponent < 0 {
            UnitOperation::Divide
        } else {
            UnitOperation::Multiply
        };
        for _ in 0..exponent.unsigned_abs() {
            unit = combine(operation, &unit, operand.unit());
        }
    }
    unlimited(|b, s| IdentifiedUnit::new(unit, IDENTITY_LIMITS, b, s).unwrap())
        .expect("compound identity")
}

fn record_compound_source(
    fixture: &mut support::rt_side::Fixture,
    magnitude: i64,
    terms: &[(&str, i64)],
) -> (Quantity, IdentifiedUnit) {
    let identified = compound_unit(fixture, terms);
    assert_eq!(
        unlimited(|b, s| {
            let unit = identified.unit().checked_copy(b, s).unwrap();
            fixture.units.insert(unit, b, s).unwrap()
        })
        .expect("retain compound"),
        identified.id()
    );
    (
        Quantity::new(support::rt_side::ratio(magnitude, 1), identified.id()),
        identified,
    )
}

#[trace("FR-014-AC-48", "TC-024")]
#[test]
fn compound_source_u22_agrees_under_value_bounds_and_storage() {
    let mut fixture = support::rt_side::named_fixture(&support::GraphSpec::conversions());
    for (target_name, bounds, expected) in [
        (
            "m2",
            support::rt_side::unit_tuple([17, 0, 0, 1, 1]),
            Some(4),
        ),
        (
            "cm2",
            support::rt_side::unit_tuple([17, 0, 0, 1, 1]),
            Some(40000),
        ),
        // FR-014-AC-6: the 16-bit result fits bound 16, where FSpec stops.
        (
            "cm2",
            support::rt_side::unit_tuple([16, 0, 0, 1, 1]),
            Some(40000),
        ),
        ("cm2", support::rt_side::unit_tuple([15, 0, 0, 1, 1]), None),
    ] {
        let (source, _) = record_compound_source(&mut fixture, 4, &[("m", 2)]);
        let target = fixture.unit(target_name);
        let source = fixture.resolve(&source);
        agree2! {
            limits: bounds,
            setup: {},
            direct: |bounds, storage| direct(source, &target, bounds, storage),
            generated: |bounds, storage| typed(compound_source(source, &target, bounds, storage)),
        };
        let actual = support::rt_side::with_owners(bounds, |bounds, storage| {
            typed(compound_source(source, &target, bounds, storage))
        });
        match expected {
            Some(value) => assert_eq!(
                actual,
                Ok(Outcome::Completed(Quantity::new(
                    support::rt_side::ratio(value, 1),
                    target.id(),
                ))),
                "{target_name}"
            ),
            None => assert!(matches!(
                actual,
                Ok(Outcome::Stopped(filament_exact::Stop::ValueLimit {
                    limit: filament_exact::LimitKind::IntegerBits,
                    bound: 15,
                    ..
                }))
            )),
        }
    }
}

#[trace("FR-014-AC-61", "TC-024")]
#[test]
fn compound_target_u25_first_step_agrees_under_value_bounds_and_storage() {
    let fixture = support::rt_side::named_fixture(&support::GraphSpec::conversions());
    let target = compound_unit(&fixture, &[("kg", 1), ("m", 2), ("s", -2)]);
    let source = fixture.qi(1, "N_m");
    let source = fixture.resolve(&source);
    let bounds = support::rt_side::UNLIMITED;
    agree2! {
        limits: bounds,
        setup: {},
        direct: |bounds, storage| direct(source, &target, bounds, storage),
        generated: |bounds, storage| typed(compound_target(source, &target, bounds, storage)),
    };
    let actual = support::rt_side::with_owners(bounds, |bounds, storage| {
        typed(compound_target(source, &target, bounds, storage))
    });
    assert_eq!(
        actual,
        Ok(Outcome::Completed(Quantity::new(
            support::rt_side::ratio(1, 1),
            target.id(),
        )))
    );
    let first = actual
        .expect("first conversion is well typed")
        .completed()
        .unwrap();
    let mut scope = support::rt_side::UnitScope::new(&fixture.units);
    assert!(
        scope.resolve(&first).is_none(),
        "compound metadata is not in the source table"
    );
    form(&mut scope, &target);
    let joule = fixture.unit("J");
    let input = scope
        .resolve(&first)
        .expect("caller retained the compound unit");
    agree2! {
        limits: bounds,
        setup: {},
        direct: |bounds, storage| direct(input, &joule, bounds, storage),
        generated: |bounds, storage| typed(compound_source(input, &joule, bounds, storage)),
    };
    let second = support::rt_side::with_owners(bounds, |bounds, storage| {
        typed(compound_source(input, &joule, bounds, storage))
    });
    assert_eq!(
        second,
        Ok(Outcome::Completed(Quantity::new(
            support::rt_side::ratio(1, 1),
            joule.id(),
        )))
    );
}

/// The exponent is an inline Integer literal in the admitted package. Its
/// generated oracle must still agree with the owning runtime on the U12 square.
#[trace("FR-014-AC-58", "TC-024")]
#[test]
fn inline_integer_exponent_u12_square_agrees_under_value_bounds_and_storage() {
    let fixture = support::rt_side::named_fixture(&support::GraphSpec::conversions());
    let expected_unit = compound_unit(&fixture, &[("m", 2)]);
    let expected = Quantity::new(support::rt_side::ratio(4, 1), expected_unit.id());
    let base = fixture.qi(2, "m");
    let base = fixture.resolve(&base);
    let exponent = Integer::from(2_i64);
    let bounds = support::rt_side::UNLIMITED;
    let generated = |bounds: &Bounds, storage: &StorageBudget| {
        quantity_square(base, &exponent, bounds, storage).map_err(|stop| match stop {
            OracleStop::Quantity(cause) => cause,
            other => panic!("unexpected generated stop: {other:?}"),
        })
    };
    agree2! {
        limits: bounds,
        setup: {},
        direct: |bounds, storage| evaluate_quantity_unit(QuantityOperation::Power(base, &exponent), bounds, storage),
        generated: |bounds, storage| generated(bounds, storage),
    };
    let actual = support::rt_side::with_owners(bounds, generated);
    let (value, unit) = match actual {
        Ok(Outcome::Completed((value, unit))) => (value, unit),
        other => panic!("U12 square did not complete: {other:?}"),
    };
    assert_eq!(value, expected);
    assert_eq!(unit, expected_unit);
}

#[trace("FR-014-AC-59", "TC-024")]
#[test]
fn generated_compound_product_chains_into_another_multiply() {
    use filament_semantic_value::quantity::UnitScope;

    let fixture = support::rt_side::named_fixture(&support::GraphSpec::conversions());
    let (left, right, following) = (fixture.qi(2, "m"), fixture.qi(3, "s"), fixture.qi(2, "m"));
    let left = fixture.resolve(&left);
    let right = fixture.resolve(&right);
    let bounds = support::rt_side::UNLIMITED;
    let typed_quantity = |result: Result<_, OracleStop>| {
        result.map_err(|stop| match stop {
            OracleStop::Quantity(cause) => cause,
            other => panic!("unexpected generated stop: {other:?}"),
        })
    };
    agree2! {
        limits: bounds,
        setup: {},
        direct: |bounds, storage| evaluate_quantity_unit(QuantityOperation::Multiply(left, right), bounds, storage),
        generated: |bounds, storage| typed_quantity(quantity_product(left, right, bounds, storage)),
    };
    let first = support::rt_side::with_owners(bounds, |bounds, storage| {
        typed_quantity(quantity_product(left, right, bounds, storage))
    });
    let (product, product_unit) = match first {
        Ok(Outcome::Completed((product, unit))) => (product, unit),
        other => panic!("first generated product did not complete: {other:?}"),
    };
    assert_eq!(*product.magnitude(), support::rt_side::ratio(6, 1));
    let mut scope = UnitScope::new(&fixture.units);
    assert!(
        scope.resolve(&product).is_none(),
        "compound result needs its paired unit"
    );
    form(&mut scope, &product_unit);
    let product = scope.resolve(&product).expect("retained compound result");
    let following = scope.resolve(&following).expect("retained source unit");
    agree2! {
        limits: bounds,
        setup: {},
        direct: |bounds, storage| evaluate_quantity_unit(QuantityOperation::Multiply(product, following), bounds, storage),
        generated: |bounds, storage| typed_quantity(compound_chain(product, following, bounds, storage)),
    };
    let second = support::rt_side::with_owners(bounds, |bounds, storage| {
        typed_quantity(compound_chain(product, following, bounds, storage))
    });
    let (value, unit) = match second {
        Ok(Outcome::Completed((value, unit))) => (value, unit),
        other => panic!("chained generated product did not complete: {other:?}"),
    };
    assert_eq!(*value.magnitude(), support::rt_side::ratio(12, 1));
    assert_eq!(value.unit(), &unit.id());
    assert_eq!(unit, compound_unit(&fixture, &[("m", 2), ("s", 1)]));
}
