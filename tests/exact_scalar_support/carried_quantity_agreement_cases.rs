// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Agent-IX

//! Native execution of the published CQ-E vectors, without reproducing conversion semantics.
#[path = "agreement.rs"]
#[macro_use]
mod support;
mod generated {
    pub use filament_exact_scalar_oracles::*;
    include!(concat!(env!("CARGO_MANIFEST_DIR"), "/names.rs"));
}
use filament_exact::{
    CarriedQuantityType, DecimalLoss, DecimalType, IllTyped, Integer, IntegerInterval, LimitKind,
    Needed, Outcome, QuantityCarrier, Rational, RationalDomain, RoundingMode,
};
use filament_semantic_value::quantity::{Conversion, ConvertedValue, QuantityTarget};
use ix_trace_rs::trace;
use serde_json::Value;
use support::rt_side::{big, unlimited};

fn carrier(vectors: &Value) -> QuantityCarrier {
    let target = &vectors["nodes"][generated::TARGET];
    let node = &vectors["nodes"][target["carrier"].as_str().unwrap()];
    let integer = |name: &str| big(&node[name].to_string());
    let interval = |lo: &str, hi: &str| {
        unlimited(|b, s| IntegerInterval::construct(integer(lo), integer(hi), b, s).unwrap())
    };
    let rounding = RoundingMode::from_code(target["rounding"].as_str().unwrap()).unwrap();
    match node["form"].as_str().unwrap() {
        "integer_range" => QuantityCarrier::Integer {
            domain: interval("min", "max"),
            rounding,
        },
        "decimal_range" => QuantityCarrier::Decimal(unlimited(|b, s| {
            DecimalType::from_bounds(
                integer("coefficient_min"),
                integer("coefficient_max"),
                node["scale_min"].as_u64().unwrap(),
                node["scale_max"].as_u64().unwrap(),
                rounding,
                b,
                s,
            )
            .unwrap()
            .unwrap()
        })),
        "rational_range" => QuantityCarrier::Rational(unlimited(|b, s| {
            RationalDomain::construct(
                interval("numerator_min", "numerator_max"),
                interval("denominator_min", "denominator_max"),
                b,
                s,
            )
            .unwrap()
        })),
        other => panic!("unknown published carrier {other}"),
    }
}
/// The canonical decimal spelling of `value`.
fn spelling_of(value: &Integer) -> String {
    unlimited(|b, s| value.to_decimal_text(b, s).unwrap().as_str().to_owned())
}
fn loss_json(loss: Option<&DecimalLoss>) -> Value {
    let number = |value: &Integer| spelling_of(value).parse::<i64>().unwrap();
    loss.map_or(Value::Null, |loss| {
        let denominator = unlimited(|b, s| loss.exact_denominator(b, s).unwrap());
        serde_json::json!({
            "exact_numerator":number(loss.exact_numerator()),
            "exact_denominator":number(&denominator),
            "rounded_coefficient":number(loss.rounded_coefficient()),
            "rounded_scale":loss.rounded_scale(),"mode":loss.mode().as_str()
        })
    })
}
fn project(
    result: Result<Outcome<(Conversion, CarriedQuantityType)>, generated::OracleStop>,
    expected: &CarriedQuantityType,
) -> Result<Outcome<Conversion>, IllTyped> {
    result
        .map_err(|stop| match stop {
            generated::OracleStop::IllTyped(cause) => cause,
            other => panic!("unexpected generated stop {other:?}"),
        })
        .map(|outcome| match outcome {
            Outcome::Completed((conversion, retained)) => {
                assert_eq!(
                    &retained, expected,
                    "full bounded carrier identity survives generation"
                );
                Outcome::Completed(conversion)
            }
            Outcome::Stopped(reason) => Outcome::Stopped(reason),
        })
}
#[trace("TC-024", "FR-014-AC-62")]
#[trace("TC-024", "FR-014-AC-63")]
#[trace("TC-024", "FR-014-AC-64")]
#[trace("TC-024", "FR-014-AC-65")]
#[test]
fn published_carried_values_losses_units_and_bounded_outcomes_agree() {
    let root =
        std::path::PathBuf::from(std::env::var_os("FSPEC_DIR").expect("published FSpec checkout"));
    let vectors: Value = serde_json::from_slice(
        &std::fs::read(root.join("proposals/checked-package-v2/quantity-carrier-vectors.json"))
            .unwrap(),
    )
    .unwrap();
    let rows = vectors["evaluation"].as_array().unwrap();
    assert_eq!(
        rows.iter()
            .map(|r| r["id"].as_str().unwrap().to_owned())
            .collect::<Vec<_>>(),
        (1..=26).map(|i| format!("CQ-E{i:02}")).collect::<Vec<_>>()
    );
    let fixture = support::rt_side::named_fixture(&support::GraphSpec::conversions());
    let target = fixture.unit("m");
    let carried_target = QuantityTarget::Carried(carrier(&vectors));
    let expected_type = CarriedQuantityType::new(target.id(), carrier(&vectors));
    let mut executed = 0;
    let mut failed = Vec::new();
    for row in rows.iter().filter(|row| row["target"] == generated::TARGET) {
        if row["expected"]["disposition"] == "incomplete"
            && row["expected"]["limit_kind"] != "decimal_digits"
        {
            continue;
        }
        executed += 1;
        let id = row["id"].as_str().unwrap();
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let spelling = row["source"]["magnitude"].as_str().unwrap();
            let (n, d) = spelling.split_once('/').unwrap_or((spelling, "1"));
            let source = fixture.q(
                unlimited(|b, s| Rational::from_parts(&big(n), &big(d), b, s).unwrap()),
                row["source"]["unit"].as_str().unwrap(),
            );
            let source = fixture.resolve(&source);
            let published = if row["limits"].is_null() {
                support::rt_side::UNLIMITED
            } else {
                // Published order is L(bits, digits, edges, occurrences, work
                // units, result units) with scale_expansion 0; value limits
                // carry neither work nor result units.
                let limit = |i: usize| row["limits"][i].as_u64().unwrap();
                support::rt_side::unit_tuple([limit(0), limit(1), 0, limit(2), limit(3)])
            };
            // FR-014-AC-65: rows where the locked owner differs from FSpec.
            let owner_stop = match id {
                "CQ-E07" | "CQ-E08" => Some((LimitKind::ScaleExpansion, 2)),
                "CQ-E11" => Some((LimitKind::ScaleExpansion, 4_294_967_295)),
                "CQ-E12" => Some((LimitKind::DecimalDigits, 3)),
                "CQ-E13" | "CQ-E14" => Some((LimitKind::DecimalDigits, 1)),
                _ => None,
            };
            // An excepted row runs again at unlimited limits, where FSpec's
            // disposition applies. CQ-E11's disposition is itself a limit stop,
            // and an unlimited scale would materialize 10^4294967295.
            let unlimited_pass =
                (owner_stop.is_some() && id != "CQ-E11").then_some(support::rt_side::UNLIMITED);
            for (pass, bounds) in std::iter::once(published).chain(unlimited_pass).enumerate() {
                agree2! { limits: bounds, setup: {}, direct: |bounds, storage| convert_quantity(source,target.unit(),&carried_target,bounds,storage), generated: |bounds, storage| project(generated::convert(source,&target,bounds,storage),&expected_type), };
                let observed = support::rt_side::with_owners(bounds, |bounds, storage| {
                    project(
                        generated::convert(source, &target, bounds, storage),
                        &expected_type,
                    )
                });
                if let Some((kind, size)) = owner_stop.filter(|_| pass == 0) {
                    assert!(
                        matches!(
                            observed,
                            Ok(Outcome::Stopped(filament_exact::Stop::ValueLimit {
                                limit,
                                bound: 0,
                                needed: Needed::Exact(needed),
                            })) if limit == kind && needed == size
                        ),
                        "{id}: {observed:?}"
                    );
                    continue;
                }
                let expected = &row["expected"];
                match observed.expect("compatible quantity dimensions") {
                    Outcome::Completed(conversion) => {
                        assert_eq!(expected["disposition"], "completed", "{id}");
                        assert_eq!(conversion.unit(), target.unit(), "{id}: target unit");
                        match conversion.value() {
                            ConvertedValue::Exact(value) => {
                                assert_eq!(
                                    spelling_of(value.numerator()),
                                    expected["numerator"].as_str().unwrap(),
                                    "{id}"
                                );
                                assert_eq!(
                                    spelling_of(value.denominator()),
                                    expected["denominator"].as_str().unwrap(),
                                    "{id}"
                                );
                            }
                            ConvertedValue::Decimal(result) => {
                                assert_eq!(
                                    spelling_of(result.value().representation().coefficient()),
                                    expected["coefficient"].to_string(),
                                    "{id}"
                                );
                                assert_eq!(
                                    u64::from(result.value().representation().scale()),
                                    expected["scale"].as_u64().unwrap(),
                                    "{id}"
                                );
                                assert_eq!(loss_json(result.loss()), expected["loss"], "{id}");
                            }
                            ConvertedValue::Integer { value, placed } => {
                                assert_eq!(
                                    spelling_of(value),
                                    expected["integer"].to_string(),
                                    "{id}"
                                );
                                assert_eq!(loss_json(placed.loss()), expected["loss"], "{id}");
                            }
                        }
                    }
                    Outcome::Stopped(filament_exact::Stop::Semantic(
                        filament_exact::SemanticStop::Refused(reason),
                    )) => {
                        assert_eq!(expected["disposition"], "refused", "{id}");
                        assert_eq!(reason.code(), expected["code"].as_str(), "{id}");
                        assert_eq!(reason.cause(), expected["cause"].as_str(), "{id}");
                    }
                    Outcome::Stopped(filament_exact::Stop::ValueLimit {
                        limit,
                        bound,
                        needed: _,
                    }) => {
                        assert_eq!(expected["disposition"], "incomplete", "{id}: {limit:?}");
                        assert_eq!(
                            limit.as_str(),
                            expected["limit_kind"].as_str().unwrap(),
                            "{id}"
                        );
                        assert_eq!(bound, expected["limit"].as_u64().unwrap(), "{id}");
                    }
                    other => panic!("{id}: unexpected outcome {other:?}"),
                }
            }
        }));
        if result.is_err() {
            failed.push(id);
        }
    }
    let incompatible = fixture.qi(1, "s");
    let incompatible = fixture.resolve(&incompatible);
    agree2! { limits: support::rt_side::UNLIMITED, setup: {}, direct: |bounds, storage|convert_quantity(incompatible,target.unit(),&carried_target,bounds,storage), generated: |bounds, storage|project(generated::convert(incompatible,&target,bounds,storage),&expected_type), };
    let rejected = support::rt_side::with_owners(support::rt_side::UNLIMITED, |bounds, storage| {
        project(
            generated::convert(incompatible, &target, bounds, storage),
            &expected_type,
        )
    });
    assert!(rejected.is_err(), "incompatible dimensions are ill typed");
    assert!(
        executed > 0,
        "every generated carrier executes published vectors"
    );
    assert!(
        failed.is_empty(),
        "published carried vectors that failed: {failed:?}"
    );
}
