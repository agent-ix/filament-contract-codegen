//! FR-014-AC-6: generated exact scalar oracles and direct Contract Runtime
//! execution agree on the FSpec TC-185, TC-186, TC-187, TC-192 and TC-193
//! vectors, in semantic outcome under equivalent size bounds and storage budgets.
//!
//! This file is not part of the `it` binary. It is the `agreement` integration
//! test of a scratch crate that `tests/it/exact_scalar_agreement.rs` writes at
//! test time from the generator's current output for the corpus request, so the
//! oracles executed here are always the ones the generator emits now. Each
//! oracle has a fixed operator and type, so a vector is an operand tuple and a
//! limit tuple taken from the TC's tabled or generated vectors.
//!
//! IR-254: every vector here runs `agree2!` (direct runtime vs. generated
//! oracle). A third, FSL value-authority leg (`agree3!`) used to run
//! alongside it; `agreement.rs`'s module doc records why it was deleted
//! rather than ported to the FSL revision this bumps to.

#[path = "agreement.rs"]
#[macro_use]
mod support;

/// The generated crate under test. `names.rs`, written beside the scratch crate's manifest at test
/// time, re-exports each generated oracle under the operation name these cases call it by.
mod generated {
    pub use filament_exact_scalar_oracles::*;
    include!(concat!(env!("CARGO_MANIFEST_DIR"), "/names.rs"));
}

use filament_exact::Quantity;
use filament_exact::{
    Bounds, Cancel, IllTyped, Integer, Outcome, StorageBudget, StorageClass, Text, ValueLimits,
};
use filament_semantic_value::enumeration::EnumValue;
use filament_semantic_value::quantity::{IdentifiedUnit, QuantityRefusal, UnitQuantity};
use generated::{
    binary32_add, binary32_numeric_equal, binary32_subtract, binary64_bit_identical,
    binary64_divide, binary64_multiply, binary64_total_order, decimal_add, decimal_at_most,
    decimal_divide, decimal_multiply, decimal_negate, decimal_round, decimal_subtract,
    divide_bounded, divide_euclidean, divide_floor, divide_truncating, enum_at_least, enum_at_most,
    enum_equal, enum_greater, enum_less, enum_not_equal, integer_add, integer_at_least,
    integer_at_most, integer_divide, integer_less, integer_multiply, integer_negate,
    integer_subtract, modulo_bounded, narrow_to_binary32, quantity_add, quantity_at_least,
    quantity_at_most, quantity_convert, quantity_divide, quantity_equal, quantity_greater,
    quantity_less, quantity_multiply, quantity_not_equal, quantity_power, quantity_subtract,
    rational_add, rational_divide, rational_greater, rational_multiply, rational_negate,
    rational_subtract, text_at_least, text_at_most, text_equal, text_greater, text_less,
    text_not_equal, OracleStop,
};
use ix_trace_rs::trace;

/// Generated oracles in `ComparisonOperator::ALL` order.
type Compare<T> = fn(&T, &T, &Bounds, &StorageBudget) -> Result<Outcome<bool>, OracleStop>;
const TEXT_COMPARISONS: [Compare<Text>; 6] = [
    text_equal,
    text_not_equal,
    text_less,
    text_at_most,
    text_greater,
    text_at_least,
];
const ENUM_COMPARISONS: [Compare<EnumValue>; 6] = [
    enum_equal,
    enum_not_equal,
    enum_less,
    enum_at_most,
    enum_greater,
    enum_at_least,
];
type QuantityCompare = for<'a, 'b> fn(
    UnitQuantity<'a>,
    UnitQuantity<'b>,
    &Bounds,
    &StorageBudget,
) -> Result<Outcome<bool>, OracleStop>;
const QUANTITY_COMPARISONS: [QuantityCompare; 6] = [
    quantity_equal,
    quantity_not_equal,
    quantity_less,
    quantity_at_most,
    quantity_greater,
    quantity_at_least,
];

/// An oracle over an infallible runtime operator. Its generated constants are
/// valid, so a stop is a generator defect.
fn done<T>(result: Result<Outcome<T>, OracleStop>) -> Outcome<T> {
    result.unwrap_or_else(|stop| panic!("generated oracle stopped: {stop:?}"))
}

/// An oracle over a runtime operator that can refuse its operands as ill-typed.
fn typed<T>(result: Result<Outcome<T>, OracleStop>) -> Result<Outcome<T>, IllTyped> {
    result.map_err(|stop| match stop {
        OracleStop::IllTyped(ill) => ill,
        other => panic!("generated oracle stopped: {other:?}"),
    })
}

/// Fails when any named row of an agreement test compared nothing, so a row whose loop never runs
/// cannot pass as agreement.
fn assert_rows_agreed(rows: &[(&str, usize)]) {
    for (row, agreements) in rows {
        assert!(
            *agreements > 0,
            "row {row} yields 0 agreements; an agreement row that compares nothing is not agreement"
        );
    }
}

// Deliberately untraced: this exists as `render_scalar`'s (`src/kani/generate/scalar.rs`) F1
// mutation-testing vehicle, not to satisfy a numbered acceptance criterion. It runs the real
// generated oracle directly -- no Kani/CBMC involved -- to prove, by actual execution, that
// `filament.op.integer.add` over `[-1000,1000]` refuses an out-of-domain result rather than
// completing it: exactly the fact `render_scalar`'s rendered `sound` assertion now checks. The
// accompanying generator mutation (`integer_arithmetic_bound` in `src/oracle/scalar/render.rs`, forcing
// its `Bounded` arm to also emit `None`) is not committed; it is a one-time proof, captured in
// this change's own review transcript, that removing the domain check makes this same call
// return `Completed(2000)` instead -- the input this test already knows must not complete.
#[test]
fn integer_add_refuses_a_result_leaving_its_declared_domain() {
    let bounds = Bounds::new(
        ValueLimits {
            integer_bits: u64::MAX,
            decimal_digits: u64::MAX,
            scale_expansion: u64::MAX,
            text_input_bytes: u64::MAX,
            text_scalars: u64::MAX,
            normalized_scalars: u64::MAX,
            unit_edges: u64::MAX,
            value_occurrences: u64::MAX,
        },
        Cancel::new(),
    );
    let storage = StorageBudget::new(StorageClass::Workspace, u64::MAX);
    let outcome = integer_add(
        &Integer::from(1000_i64),
        &Integer::from(1000_i64),
        &bounds,
        &storage,
    )
    .expect("the generated oracle never stops for well-typed operands");
    assert!(
        !matches!(outcome, Outcome::Completed(_)),
        "1000 + 1000 leaves [-1000,1000] and must never be reported Completed: {outcome:?}"
    );
    assert!(
        matches!(outcome, Outcome::Stopped(filament_exact::Stop::Semantic(filament_exact::SemanticStop::Refused(_)))),
        "an out-of-domain integer arithmetic result is Refused, not Undefined or Stopped: {outcome:?}"
    );
}

#[trace("FR-014-AC-6", "TC-024")]
#[test]
fn tc_024_tc192_division_and_modulus_oracles_agree() {
    const DIV_08: [u64; 8] = [3, 0, 0, 0, 0, 0, 0, 2];
    const DIV_10: [u64; 8] = [3, 0, 0, 0, 0, 0, 0, 1];
    let with = |mut base: [u64; 8], index: usize, value: u64| {
        base[index] = value;
        base
    };
    let mut vectors = 0_usize;
    for a in -20_i128..=20 {
        for b in -20_i128..=20 {
            agree2! {
                limits: UNLIMITED,
                setup: { let (a, b) = (int(a), int(b)); },
                direct: |bounds, storage| (
                    divide(DivisionProfile::Truncating, DivisionMember::Quotient, &a, &b, &wide(), bounds, storage),
                    divide(DivisionProfile::Floor, DivisionMember::Quotient, &a, &b, &wide(), bounds, storage),
                    divide(DivisionProfile::Euclidean, DivisionMember::Quotient, &a, &b, &wide(), bounds, storage),
                ),
                generated: |bounds, storage| (
                    done(divide_truncating(&a, &b, bounds, storage)),
                    done(divide_floor(&a, &b, bounds, storage)),
                    done(divide_euclidean(&a, &b, bounds, storage)),
                ),
            };
            agree2! {
                limits: UNLIMITED,
                setup: { let (a, b) = (int(a), int(b)); let bounded = bounded_domain(-5, 5); },
                direct: |bounds, storage| divide(DivisionProfile::Truncating, DivisionMember::Quotient, &a, &b, &bounded, bounds, storage),
                generated: |bounds, storage| done(divide_bounded(&a, &b, bounds, storage)),
            };
            agree2! {
                limits: UNLIMITED,
                setup: { let (a, b) = (int(a), int(b)); let bounded = bounded_domain(-5, 5); },
                direct: |bounds, storage| modulo(&a, &b, &bounded, bounds, storage),
                generated: |bounds, storage| done(modulo_bounded(&a, &b, bounds, storage)),
            };
            vectors += 5;
        }
    }
    assert_rows_agreed(&[("TC-192 generated vectors", vectors)]);
    assert_eq!(vectors, 5 * 41 * 41);

    // DIV-08/10 value limits and division-by-zero behavior.
    let mut named = 0_usize;
    for (a, b, limit_tuple) in [
        (7, 3, DIV_08),
        (7, 3, with(DIV_08, 7, 1)),
        (7, 3, with(DIV_08, 0, 2)),
        (7, 0, DIV_08),
    ] {
        agree2! {
            limits: limits(limit_tuple),
            setup: { let (a, b) = (int(a), int(b)); },
            direct: |bounds, storage| divide(DivisionProfile::Truncating, DivisionMember::Quotient, &a, &b, &wide(), bounds, storage),
            generated: |bounds, storage| done(divide_truncating(&a, &b, bounds, storage)),
        };
        named += 1;
    }
    // DIV-10, DIV-11 and DIV-12 (the modulus refused before retention).
    for (a, b, limit_tuple) in [(-7, 3, DIV_10), (7, 0, DIV_10), (-9, 1, with(DIV_10, 7, 2))] {
        agree2! {
            limits: limits(limit_tuple),
            setup: { let (a, b) = (int(a), int(b)); let bounded = bounded_domain(-5, 5); },
            direct: |bounds, storage| modulo(&a, &b, &bounded, bounds, storage),
            generated: |bounds, storage| done(modulo_bounded(&a, &b, bounds, storage)),
        };
        named += 1;
    }
    assert_rows_agreed(&[("TC-192 tabled tuples", named)]);
    assert_eq!(named, 7);
    println!("TC-192 agreement: {vectors} generated vectors, {named} tabled tuples");
}

const COEFFICIENTS: [i64; 10] = [-25, -10, -7, -5, -1, 0, 1, 3, 8, 10];

#[trace("FR-014-AC-6", "TC-024")]
#[test]
fn tc_024_tc185_decimal_oracles_agree() {
    const D09: [u64; 8] = [7, 3, 2, 0, 0, 0, 0, 2];
    let operands = COEFFICIENTS
        .iter()
        .flat_map(|c| (0..3).map(move |s| (*c, s)))
        .collect::<Vec<_>>();
    let mut vectors = 0_usize;
    for (ca, sa) in &operands {
        agree2! {
            limits: UNLIMITED,
            setup: { let a = dec(*ca, *sa); let target = decimal_type(-100, 100, 0, 0, RoundingMode::NearestAway); },
            direct: |bounds, storage| evaluate_decimal(DecimalOperation::Round(&a), &target, bounds, storage),
            generated: |bounds, storage| done(decimal_round(&a, bounds, storage)),
        };
        agree2! {
            limits: UNLIMITED,
            setup: { let a = dec(*ca, *sa); let target = decimal_type(-1000, 1000, 0, 2, RoundingMode::NearestEven); },
            direct: |bounds, storage| evaluate_decimal(DecimalOperation::Negate(&a), &target, bounds, storage),
            generated: |bounds, storage| done(decimal_negate(&a, bounds, storage)),
        };
        vectors += 2;
        for (cb, sb) in &operands {
            agree2! {
                limits: UNLIMITED,
                setup: {
                    let (a, b) = (dec(*ca, *sa), dec(*cb, *sb));
                    let add = decimal_type(-1000, 1000, 0, 2, RoundingMode::NearestEven);
                    let divide = decimal_type(-1000, 1000, 0, 2, RoundingMode::TowardZero);
                },
                direct: |bounds, storage| (
                    evaluate_decimal(DecimalOperation::Add(&a, &b), &add, bounds, storage),
                    evaluate_decimal(DecimalOperation::Subtract(&a, &b), &add, bounds, storage),
                    evaluate_decimal(DecimalOperation::Multiply(&a, &b), &add, bounds, storage),
                    evaluate_decimal(DecimalOperation::Divide(&a, &b), &divide, bounds, storage),
                ),
                generated: |bounds, storage| (
                    done(decimal_add(&a, &b, bounds, storage)),
                    done(decimal_subtract(&a, &b, bounds, storage)),
                    done(decimal_multiply(&a, &b, bounds, storage)),
                    done(decimal_divide(&a, &b, bounds, storage)),
                ),
            };
            vectors += 4;
        }
    }
    assert_rows_agreed(&[("TC-185 generated vectors", vectors)]);
    assert_eq!(vectors, 2 * 30 + 4 * 30 * 30);

    // D03 (both signed halves), D05, D06, D09 exact and short, D15.
    let mut named = 0_usize;
    for coefficient in [25_i64, -25] {
        agree2! {
            limits: UNLIMITED,
            setup: { let a = dec(coefficient, 1); let target = decimal_type(-100, 100, 0, 0, RoundingMode::NearestAway); },
            direct: |bounds, storage| evaluate_decimal(DecimalOperation::Round(&a), &target, bounds, storage),
            generated: |bounds, storage| done(decimal_round(&a, bounds, storage)),
        };
        named += 1;
    }
    for ((ca, sa), (cb, sb), limit_tuple) in [
        ((1, 0), (3, 0), [u64::MAX; 8]),
        ((1, 0), (0, 0), [u64::MAX; 8]),
        ((1, 0), (0, 3), [u64::MAX; 8]),
        ((1, 0), (3, 0), D09),
    ] {
        agree2! {
            limits: limits(limit_tuple),
            setup: { let (a, b) = (dec(ca, sa), dec(cb, sb)); let target = decimal_type(-1000, 1000, 0, 2, RoundingMode::TowardZero); },
            direct: |bounds, storage| evaluate_decimal(DecimalOperation::Divide(&a, &b), &target, bounds, storage),
            generated: |bounds, storage| done(decimal_divide(&a, &b, bounds, storage)),
        };
        named += 1;
    }
    assert_rows_agreed(&[("TC-185 tabled tuples", named)]);
    assert_eq!(named, 6);

    // Decimal ordering: runtime vs. generated oracle only (`agree2!`); see
    // FR-014-AC-47 for why this file has no FSL authority leg.
    let mut ordering = 0_usize;
    for (ca, sa) in &operands {
        for (cb, sb) in &operands {
            agree2! {
                limits: UNLIMITED,
                setup: { let (a, b) = (dec(*ca, *sa), dec(*cb, *sb)); },
                direct: |bounds, storage| order_numbers(OrderingOperator::LessOrEqual, OrderedOperands::Decimals(&a, &b), bounds, storage),
                generated: |bounds, storage| done(decimal_at_most(&a, &b, bounds, storage)),
            };
            ordering += 1;
        }
    }
    for limit_tuple in [[5, 2, 1, 0, 0, 0, 0, 2], [4, 2, 1, 0, 0, 0, 0, 2]] {
        agree2! {
            limits: limits(limit_tuple),
            setup: { let (a, b) = (dec(15, 1), dec(2, 0)); },
            direct: |bounds, storage| order_numbers(OrderingOperator::LessOrEqual, OrderedOperands::Decimals(&a, &b), bounds, storage),
            generated: |bounds, storage| done(decimal_at_most(&a, &b, bounds, storage)),
        };
        ordering += 1;
    }
    assert_rows_agreed(&[("TC-185 ordering", ordering)]);
    assert_eq!(ordering, 30 * 30 + 2);
    println!(
        "TC-185 agreement: {vectors} generated and {named} tabled, {ordering} ordering runtime-only"
    );
}

const E_ACUTE: &str = "\u{e9}";
const E_COMBINING: &str = "e\u{301}";
const SEQUENCES: [&str; 12] = [
    "",
    "a",
    "b",
    "ab",
    E_ACUTE,
    E_COMBINING,
    "\u{fb00}",
    "ff",
    "\u{7f}",
    "\u{80}",
    "\u{1e0a}\u{323}",
    "\u{1e0c}\u{307}",
];

#[trace("FR-014-AC-6", "TC-024")]
#[test]
fn tc_024_tc186_text_and_enum_oracles_agree() {
    const T11: [u64; 8] = [0, 0, 0, 5, 3, 2, 0, 2];
    const T14: [u64; 8] = [0, 0, 0, 5, 3, 0, 0, 2];
    // The six `[0, 4]` text admissions are not generated today: no catalogued `convert`
    // identity admits a text operand, so Contract IR refuses their nodes
    // (`tc_024_text_admission_corpus_is_refused_by_ir_today`).
    let mut comparisons = 0_usize;
    for (o, compare) in TEXT_COMPARISONS.into_iter().enumerate() {
        for p in 0..6_usize {
            for left in SEQUENCES {
                for right in SEQUENCES {
                    agree2! {
                        limits: UNLIMITED,
                        setup: { let (l, r) = (text(left, TextProfile::ALL[p]), text(right, TextProfile::ALL[p])); },
                        direct: |bounds, storage| compare_text(ComparisonOperator::ALL[o], &l, &r, bounds, storage),
                        generated: |bounds, storage| typed(compare(&l, &r, bounds, storage)),
                    };
                    comparisons += 1;
                }
            }
        }
    }
    // T10 distinct profiles, T11 NFC tuple, T14 non-normalizing tuples.
    for (left, lp, right, rp, limit_tuple) in [
        ("abc", 1, "abc", 5, [0; 8]),
        (E_ACUTE, 1, E_COMBINING, 1, T11),
        (E_ACUTE, 0, E_COMBINING, 0, T14),
        (E_ACUTE, 5, E_COMBINING, 5, T14),
    ] {
        agree2! {
            limits: limits(limit_tuple),
            setup: { let (l, r) = (text(left, TextProfile::ALL[lp]), text(right, TextProfile::ALL[rp])); },
            direct: |bounds, storage| compare_text(ComparisonOperator::Less, &l, &r, bounds, storage),
            generated: |bounds, storage| typed(text_less(&l, &r, bounds, storage)),
        };
        comparisons += 1;
    }
    assert_rows_agreed(&[("TC-186 text comparisons", comparisons)]);
    assert_eq!(comparisons, 6 * 6 * 12 * 12 + 4);

    // T07, T08, T09 (recomputed keys) and T15 over every declaration pair.
    let declarations: [(&str, bool, &[&str]); 4] = [
        ("One", true, &["ONLY"]),
        ("Ordered", true, &["C", "A", "B"]),
        ("Unordered", false, &["A", "B", "C"]),
        ("Other", true, &["A", "B", "C"]),
    ];
    let mut enums = 0_usize;
    for (ln, lo, lm) in declarations {
        for (rn, ro, rm) in declarations {
            for lc in lm {
                for rc in rm {
                    for (o, compare) in ENUM_COMPARISONS.into_iter().enumerate() {
                        for limit_tuple in [[u64::MAX; 8], [0; 8]] {
                            agree2! {
                                limits: limits(limit_tuple),
                                setup: {
                                    let left = enum_declaration(ln, lo, lm).unwrap().value(lc).unwrap();
                                    let right = enum_declaration(rn, ro, rm).unwrap().value(rc).unwrap();
                                },
                                direct: |bounds, storage| compare_enum(ComparisonOperator::ALL[o], &left, &right, bounds, storage),
                                generated: |bounds, storage| typed(compare(&left, &right, bounds, storage)),
                            };
                            enums += 1;
                        }
                    }
                }
            }
        }
    }
    assert_rows_agreed(&[("TC-186 enum comparisons", enums)]);
    assert_eq!(enums, 10 * 10 * 6 * 2);
    println!("TC-186 agreement: {comparisons} text comparisons, {enums} enum comparisons");
}

/// The unit families the generated TC-187 grid runs every same-unit operation over.
const UNIT_GRID: [&str; 6] = ["m", "cm", "in", "rev", "u2", "s"];

/// The TC-187 arithmetic, comparison, power and tabled-limit vectors. Exact conversion
/// vectors run separately below; scalar and compound targets remain refusal-only cases.
#[trace("FR-014-AC-6", "TC-024")]
#[test]
fn tc_024_tc187_quantity_oracles_agree() {
    let values = [(0_i64, 1_i64), (1, 1), (-7, 3), (250, 1), (5463, 20)];

    let (mut arithmetic, mut comparisons, mut powers) = (0_usize, 0_usize, 0_usize);
    for name in UNIT_GRID {
        for (ln, ld) in values {
            for (rn, rd) in values {
                agree2! {
                    limits: UNLIMITED,
                    setup: { let f = fixture(); let (a, b) = (f.q(ratio(ln, ld), name), f.q(ratio(rn, rd), name)); },
                    direct: |bounds, storage| (
                        evaluate_quantity_unit(QuantityOperation::Add(f.resolve(&a), f.resolve(&b)), bounds, storage),
                        evaluate_quantity_unit(QuantityOperation::Subtract(f.resolve(&a), f.resolve(&b)), bounds, storage),
                        evaluate_quantity_unit(QuantityOperation::Multiply(f.resolve(&a), f.resolve(&b)), bounds, storage),
                        evaluate_quantity_unit(QuantityOperation::Divide(f.resolve(&a), f.resolve(&b)), bounds, storage),
                    ),
                    generated: |bounds, storage| (
                        quantity_typed(quantity_add(f.resolve(&a), f.resolve(&b), bounds, storage)),
                        quantity_typed(quantity_subtract(f.resolve(&a), f.resolve(&b), bounds, storage)),
                        quantity_typed(quantity_multiply(f.resolve(&a), f.resolve(&b), bounds, storage)),
                        quantity_typed(quantity_divide(f.resolve(&a), f.resolve(&b), bounds, storage)),
                    ),
                };
                arithmetic += 4;
                for (o, compare) in QUANTITY_COMPARISONS.into_iter().enumerate() {
                    agree2! {
                        limits: UNLIMITED,
                        setup: { let f = fixture(); let (a, b) = (f.q(ratio(ln, ld), name), f.q(ratio(rn, rd), name)); },
                        direct: |bounds, storage| compare_quantity(ComparisonOperator::ALL[o], f.resolve(&a), f.resolve(&b), bounds, storage),
                        generated: |bounds, storage| typed(compare(f.resolve(&a), f.resolve(&b), bounds, storage)),
                    };
                    comparisons += 1;
                }
            }
            for exponent in ["-2", "-1", "0", "1", "2", "3"] {
                agree2! {
                    limits: UNLIMITED,
                    setup: { let f = fixture(); let (a, n) = (f.q(ratio(ln, ld), name), big(exponent)); },
                    direct: |bounds, storage| evaluate_quantity_unit(QuantityOperation::Power(f.resolve(&a), &n), bounds, storage),
                    generated: |bounds, storage| quantity_typed(quantity_power(f.resolve(&a), &n, bounds, storage)),
                };
                powers += 1;
            }
        }
    }
    assert_rows_agreed(&[
        ("TC-187 same-unit arithmetic", arithmetic),
        ("TC-187 comparisons", comparisons),
        ("TC-187 powers", powers),
    ]);
    let operations = arithmetic + comparisons + powers;
    assert_eq!(operations, UNIT_GRID.len() * (5 * 5 * (4 + 6) + 5 * 6));

    // The tabled TC-187 vectors run named value limits and assert FSpec's disposition,
    // including bounded integer results: U03 and U19/U24 sums, U28 compound product,
    // U13/U21 powers, U23 comparison tuples.
    let add = Arithmetic::Add;
    let mark = vectors_run();

    let run = agree_arithmetic(rt::unit_tuple([0; 5]), add, (1, "m"), (1, "s"));
    assert_arithmetic_ill_typed("U03", &run);
    let run = agree_arithmetic(rt::unit_tuple([4, 0, 0, 2, 1]), add, (2, "m"), (3, "m"));
    assert_eq!(*completed(&run, "U19").0.magnitude(), rt::ratio(5, 1));
    let run = agree_arithmetic(
        ValueLimits {
            unit_edges: 0,
            ..rt::UNLIMITED
        },
        add,
        (1, "cm"),
        (2, "cm"),
    );
    assert_eq!(*completed(&run, "U24").0.magnitude(), rt::ratio(3, 1));
    assert_vectors_since("TC-187 U03/U19/U24 sums", mark, 3);

    let mark = vectors_run();

    let multiply = Arithmetic::Multiply;
    let run = agree_arithmetic(
        rt::unit_tuple([20, 0, 0, 2, 2]),
        multiply,
        (1, "cm"),
        (1, "in"),
    );
    assert_eq!(
        *completed(&run, "U28").0.magnitude(),
        rt::ratio(127, 500_000)
    );
    // FR-014-AC-6: the 19-bit result fits bound 19, where FSpec stops.
    let run = agree_arithmetic(
        rt::unit_tuple([19, 0, 0, 2, 2]),
        multiply,
        (1, "cm"),
        (1, "in"),
    );
    assert_eq!(
        *completed(&run, "U28 at 19").0.magnitude(),
        rt::ratio(127, 500_000)
    );
    for bits in [13, 18] {
        let run = agree_arithmetic(
            rt::unit_tuple([bits, 0, 0, 2, 2]),
            multiply,
            (1, "cm"),
            (1, "in"),
        );
        assert!(
            matches!(arithmetic_outcome(&run), Ok(Outcome::Stopped(rt::Stop::ValueLimit { limit: rt::LimitKind::IntegerBits, bound, .. })) if bound == bits)
        );
    }
    assert_vectors_since("TC-187 U28 products", mark, 4);

    let mark = vectors_run();

    let run = agree_power(
        rt::unit_tuple([64, 0, 0, 1, 1]),
        (2, "m"),
        "18446744073709551616",
    );
    assert!(matches!(
        arithmetic_outcome(&run),
        Ok(Outcome::Stopped(rt::Stop::ValueLimit {
            limit: rt::LimitKind::IntegerBits,
            bound: 64,
            ..
        }))
    ));
    let run = agree_power(rt::UNLIMITED, (0, "m"), "0");
    let (one, unit) = completed(&run, "U21 0^0");
    assert_eq!(*one.magnitude(), rt::ratio(1, 1));
    assert!(unit.unit().dimension().is_dimensionless());
    let run = agree_power(rt::UNLIMITED, (0, "m"), "-1");
    assert!(matches!(
        run.0,
        Ok(Outcome::Stopped(filament_exact::Stop::Semantic(
            filament_exact::SemanticStop::Undefined(rt::Undefined::DivisionByZero)
        )))
    ));
    let run = agree_power(rt::UNLIMITED, (0, "m"), "-1");
    assert!(matches!(
        run.0,
        Ok(Outcome::Stopped(filament_exact::Stop::Semantic(
            filament_exact::SemanticStop::Undefined(rt::Undefined::DivisionByZero)
        )))
    ));
    assert_vectors_since("TC-187 U13/U21 powers", mark, 3);

    let mark = vectors_run();

    let run = agree_comparison(
        rt::unit_tuple([15, 0, 2, 2, 1]),
        rt::ComparisonOperator::Less,
        (1, "degC"),
        (2, "degC"),
    );
    assert!(matches!(run.0, Ok(Outcome::Completed(true))));
    let run = agree_comparison(
        rt::unit_tuple([15, 0, 2, 2, 1]),
        rt::ComparisonOperator::Less,
        (1, "degC"),
        (2, "degC"),
    );
    assert!(matches!(run.0, Ok(Outcome::Completed(true))));
    let run = agree_comparison(
        rt::UNLIMITED,
        rt::ComparisonOperator::Less,
        (1, "rev"),
        (2, "rev"),
    );
    assert!(matches!(run.0, Ok(Outcome::Completed(false))));
    let run = agree_comparison(
        rt::UNLIMITED,
        rt::ComparisonOperator::Equal,
        (1, "degC"),
        (1, "degC"),
    );
    assert!(matches!(run.0, Ok(Outcome::Completed(true))));
    for operator in [rt::ComparisonOperator::Less, rt::ComparisonOperator::Equal] {
        let run = agree_comparison(rt::unit_tuple([0; 5]), operator, (0, "degC"), (32, "degF"));
        assert!(matches!(run.0, Err(IllTyped { .. })));
    }
    assert_vectors_since("TC-187 U23 comparison tuples", mark, 6);
    println!("TC-187 runtime and generated-oracle agreement: {operations} grid operations, 17 tabled tuples");
}

/// Runs one comparison vector on both sides (see [`agree_arithmetic`]).
fn agree_comparison(
    bounds: ValueLimits,
    operator: rt::ComparisonOperator,
    left: (i64, &str),
    right: (i64, &str),
) -> QuantityRun<bool> {
    note_vector();
    let index = rt::ComparisonOperator::ALL
        .iter()
        .position(|candidate| *candidate == operator)
        .expect("a comparison operator");
    let compare = QUANTITY_COMPARISONS[index];
    agree2! {
        limits: bounds,
        setup: { let f = fixture(); let (a, b) = (f.qi(left.0, left.1), f.qi(right.0, right.1)); },
        direct: |bounds, storage| compare_quantity(operator, f.resolve(&a), f.resolve(&b), bounds, storage),
        generated: |bounds, storage| typed(compare(f.resolve(&a), f.resolve(&b), bounds, storage)),
    };
    let f = rt::fixture();
    let (a, b) = (f.qi(left.0, left.1), f.qi(right.0, right.1));
    (rt::with_owners(bounds, |limits, storage| {
        rt::compare_quantity(operator, f.resolve(&a), f.resolve(&b), limits, storage)
    }),)
}

use support::rt_side as rt;

thread_local! {
    /// Vectors the agreement helpers have run on this test's thread. A test measures the vectors it
    /// ran against the count its row list names, so deleting a vector call fails the test.
    static VECTORS_RUN: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

fn note_vector() {
    VECTORS_RUN.with(|ran| ran.set(ran.get() + 1));
}

fn vectors_run() -> usize {
    VECTORS_RUN.with(std::cell::Cell::get)
}

/// The vectors run since `mark`, which must equal the rows the criterion names for `row`.
fn assert_vectors_since(row: &str, mark: usize, expected: usize) {
    let ran = vectors_run() - mark;
    assert_rows_agreed(&[(row, ran)]);
    assert_eq!(ran, expected, "{row}: every named vector must run");
}

type QuantityRun<T> = (Result<Outcome<T>, IllTyped>,);
type QuantityArithmetic = Result<Outcome<(Quantity, IdentifiedUnit)>, QuantityRefusal>;
type QuantityArithmeticRun = (QuantityArithmetic,);

fn quantity_typed(
    result: Result<Outcome<(Quantity, IdentifiedUnit)>, OracleStop>,
) -> QuantityArithmetic {
    result.map_err(|stop| match stop {
        OracleStop::Quantity(cause) => cause,
        other => panic!("unexpected quantity stop: {other:?}"),
    })
}

/// Project the outcome only for the original table's expected-disposition assertion.
/// Direct/generated agreement above compares the complete paired unit too.
fn arithmetic_outcome(run: &QuantityArithmeticRun) -> Result<Outcome<&Quantity>, QuantityRefusal> {
    match &run.0 {
        Ok(Outcome::Completed((value, unit))) => {
            assert_eq!(
                value.unit(),
                &unit.id(),
                "result carries its paired owner unit"
            );
            Ok(Outcome::Completed(value))
        }
        Ok(Outcome::Stopped(stop)) => Ok(Outcome::Stopped(stop.clone())),
        Err(cause) => Err(*cause),
    }
}

#[derive(Clone, Copy)]
enum Arithmetic {
    Add,
    Subtract,
    Multiply,
    Divide,
}

impl Arithmetic {
    const ALL: [Self; 4] = [Self::Add, Self::Subtract, Self::Multiply, Self::Divide];

    fn direct(
        self,
        a: UnitQuantity<'_>,
        b: UnitQuantity<'_>,
        bounds: &Bounds,
        storage: &StorageBudget,
    ) -> QuantityArithmetic {
        rt::evaluate_quantity_unit(
            match self {
                Self::Add => rt::QuantityOperation::Add(a, b),
                Self::Subtract => rt::QuantityOperation::Subtract(a, b),
                Self::Multiply => rt::QuantityOperation::Multiply(a, b),
                Self::Divide => rt::QuantityOperation::Divide(a, b),
            },
            bounds,
            storage,
        )
    }

    fn generated(
        self,
        a: UnitQuantity<'_>,
        b: UnitQuantity<'_>,
        bounds: &Bounds,
        storage: &StorageBudget,
    ) -> QuantityArithmetic {
        quantity_typed(match self {
            Self::Add => quantity_add(a, b, bounds, storage),
            Self::Subtract => quantity_subtract(a, b, bounds, storage),
            Self::Multiply => quantity_multiply(a, b, bounds, storage),
            Self::Divide => quantity_divide(a, b, bounds, storage),
        })
    }
}

/// Runs one binary quantity vector on the direct runtime and the generated oracle, requires them
/// to agree in semantic outcome and returns the runtime run for the vector's own
/// expected-disposition assertions.
fn agree_arithmetic(
    bounds: ValueLimits,
    operation: Arithmetic,
    left: (i64, &str),
    right: (i64, &str),
) -> QuantityArithmeticRun {
    note_vector();
    agree2! {
        limits: bounds,
        setup: { let f = fixture(); let (a, b) = (f.qi(left.0, left.1), f.qi(right.0, right.1)); },
        direct: |bounds, storage| operation.direct(f.resolve(&a), f.resolve(&b), bounds, storage),
        generated: |bounds, storage| operation.generated(f.resolve(&a), f.resolve(&b), bounds, storage),
    };
    let f = rt::fixture();
    let (a, b) = (f.qi(left.0, left.1), f.qi(right.0, right.1));
    let outcome = rt::with_owners(bounds, |bounds, storage| {
        operation.direct(f.resolve(&a), f.resolve(&b), bounds, storage)
    });
    (outcome,)
}

/// The power counterpart of [`agree_arithmetic`].
fn agree_power(bounds: ValueLimits, base: (i64, &str), exponent: &str) -> QuantityArithmeticRun {
    note_vector();
    agree2! {
        limits: bounds,
        setup: { let f = fixture(); let (a, n) = (f.qi(base.0, base.1), big(exponent)); },
        direct: |b, s| evaluate_quantity_unit(QuantityOperation::Power(f.resolve(&a), &n), b, s),
        generated: |b, s| quantity_typed(quantity_power(f.resolve(&a), &n, b, s)),
    };
    let f = rt::fixture();
    let (a, n) = (f.qi(base.0, base.1), rt::big(exponent));
    let outcome = rt::with_owners(bounds, |b, s| {
        rt::evaluate_quantity_unit(rt::QuantityOperation::Power(f.resolve(&a), &n), b, s)
    });
    (outcome,)
}

/// The vector refused `ill_typed` before arithmetic.
fn assert_arithmetic_ill_typed(row: &str, run: &QuantityArithmeticRun) {
    assert!(
        matches!(run.0, Err(QuantityRefusal::IllTyped(IllTyped { .. }))),
        "{row}: expected refused ill_typed, got {:?}",
        run.0
    );
}

/// The ascending compound-unit terms of a quantity, by base-unit name.
fn compound_terms(unit: &IdentifiedUnit) -> Vec<(rt::NodeKey, Integer)> {
    match unit.unit() {
        rt::QuantityUnit::Compound(unit) => unit
            .terms()
            .map(|(key, exponent)| (key, rt::copy_int(exponent)))
            .collect(),
        other => panic!("expected a compound unit, got {other:?}"),
    }
}

fn expected_terms(f: &rt::Fixture, terms: &[(&str, i64)]) -> Vec<(rt::NodeKey, Integer)> {
    let mut expected: Vec<_> = terms
        .iter()
        .map(|(name, exponent)| (f.key(name), Integer::from(*exponent)))
        .collect();
    expected.sort_by(|(left, _), (right, _)| left.cmp(right));
    expected
}

fn completed(run: &QuantityArithmeticRun, row: &str) -> (Quantity, IdentifiedUnit) {
    match &run.0 {
        Ok(Outcome::Completed((quantity, unit))) => (
            rt::unlimited(|b, s| quantity.checked_copy(b, s).unwrap()),
            rt::copy_unit(unit),
        ),
        other => panic!("{row}: expected a completed quantity, got {other:?}"),
    }
}

/// TC-187 U12: quantity multiplication, division and power under canonical compound units, with
/// the `s` family the grid needs for a mixed-unit product.
#[trace("FR-014-AC-6", "FR-014-AC-58", "TC-024")]
#[test]
fn tc_024_tc187_u12_compound_unit_products_agree() {
    let f = rt::fixture();
    let unlimited = rt::UNLIMITED;
    let mark = vectors_run();

    let product = agree_arithmetic(unlimited, Arithmetic::Multiply, (2, "m"), (3, "s"));
    let (quantity, unit) = completed(&product, "2 m * 3 s");
    assert_eq!(*quantity.magnitude(), rt::ratio(6, 1));
    assert_eq!(
        compound_terms(&unit),
        expected_terms(&f, &[("m", 1), ("s", 1)])
    );

    let quotient = agree_arithmetic(unlimited, Arithmetic::Divide, (6, "m"), (2, "s"));
    let (quantity, unit) = completed(&quotient, "6 m / 2 s");
    assert_eq!(*quantity.magnitude(), rt::ratio(3, 1));
    assert_eq!(
        compound_terms(&unit),
        expected_terms(&f, &[("m", 1), ("s", -1)])
    );

    let square = agree_power(unlimited, (2, "m"), "2");
    let (quantity, unit) = completed(&square, "(2 m)^2");
    assert_eq!(*quantity.magnitude(), rt::ratio(4, 1));
    assert_eq!(compound_terms(&unit), expected_terms(&f, &[("m", 2)]));

    let cancelled = agree_arithmetic(unlimited, Arithmetic::Divide, (5, "m"), (5, "m"));
    let (quantity, unit) = completed(&cancelled, "5 m / 5 m");
    assert_eq!(*quantity.magnitude(), rt::ratio(1, 1));
    assert!(unit.unit().dimension().is_dimensionless());
    assert!(compound_terms(&unit).is_empty());
    assert_vectors_since("TC-187 U12 products", mark, 4);
}

/// TC-187 U02: the normalized dimension map drops zero exponents; `(L*T)/T` is `L` and `L^0` is
/// the empty dimension, both in the retained sorted maps and through the quantity operators.
#[trace("FR-014-AC-6", "TC-024")]
#[test]
fn tc_024_tc187_u02_dimension_normalization_agrees() {
    let f = rt::fixture();
    let (l, t) = (f.unit("m"), f.unit("s"));
    let (l, t) = (l.unit().dimension(), t.unit().dimension());
    let normalized = rt::unlimited(|b, s| l.multiply(t, b, s).unwrap().divide(t, b, s).unwrap());
    assert_eq!(&normalized, l);
    assert_eq!(
        normalized
            .exponents()
            .map(|(k, e)| (k, rt::copy_int(e)))
            .collect::<Vec<_>>(),
        vec![(f.key("L"), Integer::from(1_i64))]
    );
    let zeroth = rt::unlimited(|b, s| l.power(&rt::int(0), b, s).unwrap());
    assert!(zeroth.is_dimensionless());
    assert_eq!(zeroth.exponents().count(), 0);

    // The same normalization through the operators both sides execute: (1 m * 1 s) / 1 s.
    let mark = vectors_run();
    note_vector();
    agree2! {
        limits: UNLIMITED,
        setup: { let f = fixture(); let (a, b) = (f.qi(1, "m"), f.qi(1, "s")); },
        direct: |bounds, storage| {
            let product = evaluate_quantity_unit(QuantityOperation::Multiply(f.resolve(&a), f.resolve(&b)), bounds, storage);
            let quotient = match &product {
                Ok(Outcome::Completed((p, unit))) => {
                    let mut scope = UnitScope::new(&f.units);
                    rt::form(&mut scope, unit);
                    Some(evaluate_quantity_unit(QuantityOperation::Divide(scope.resolve(p).unwrap(), scope.resolve(&b).unwrap()), bounds, storage))
                }
                _ => None,
            };
            (product, quotient)
        },
        generated: |bounds, storage| {
            let product = quantity_typed(quantity_multiply(f.resolve(&a), f.resolve(&b), bounds, storage));
            let quotient = match &product {
                Ok(Outcome::Completed((p, unit))) => {
                    let mut scope = UnitScope::new(&f.units);
                    rt::form(&mut scope, unit);
                    Some(quantity_typed(quantity_divide(scope.resolve(p).unwrap(), scope.resolve(&b).unwrap(), bounds, storage)))
                }
                _ => None,
            };
            (product, quotient)
        },
    };
    let (a, b) = (f.qi(1, "m"), f.qi(1, "s"));
    let (product, quotient) = rt::with_owners(rt::UNLIMITED, |bounds, storage| {
        let product = rt::evaluate_quantity_unit(
            rt::QuantityOperation::Multiply(f.resolve(&a), f.resolve(&b)),
            bounds,
            storage,
        );
        let quotient = match &product {
            Ok(Outcome::Completed((p, unit))) => {
                let mut scope = rt::UnitScope::new(&f.units);
                rt::form(&mut scope, unit);
                Some(rt::evaluate_quantity_unit(
                    rt::QuantityOperation::Divide(
                        scope.resolve(p).unwrap(),
                        scope.resolve(&b).unwrap(),
                    ),
                    bounds,
                    storage,
                ))
            }
            _ => None,
        };
        (product, quotient)
    });
    assert!(matches!(product, Ok(Outcome::Completed(_))));
    let Some(Ok(Outcome::Completed((quantity, unit)))) = quotient else {
        panic!("(1 m * 1 s) / 1 s must complete");
    };
    assert_eq!(quantity.unit(), &unit.id());
    assert_eq!(unit.unit().dimension(), l);
    assert_eq!(compound_terms(&unit), expected_terms(&f, &[("m", 1)]));

    let power = agree_power(rt::UNLIMITED, (1, "m"), "0");
    let (_quantity, unit) = completed(&power, "(1 m)^0");
    assert!(unit.unit().dimension().is_dimensionless());
    assert_vectors_since("TC-187 U02 normalization", mark, 2);
}

/// TC-187 U05: arithmetic, comparison-free operators and a power on a nonzero-offset point
/// (`degC`, `degF`) are refused `ill_typed` before evaluation.
#[trace("FR-014-AC-6", "TC-024")]
#[test]
fn tc_024_tc187_u05_affine_point_arithmetic_is_refused_alike() {
    let mark = vectors_run();
    for (left, right) in [
        ((1, "degC"), (2, "degC")),
        ((1, "degF"), (2, "degF")),
        ((1, "degC"), (2, "degF")),
    ] {
        for operation in Arithmetic::ALL {
            let run = agree_arithmetic(rt::UNLIMITED, operation, left, right);
            assert_arithmetic_ill_typed("U05 binary", &run);
        }
    }
    for unit in ["degC", "degF"] {
        for exponent in ["-1", "0", "2"] {
            let run = agree_power(rt::UNLIMITED, (3, unit), exponent);
            assert_arithmetic_ill_typed("U05 power", &run);
        }
    }
    assert_vectors_since("TC-187 U05 affine points", mark, 3 * 4 + 2 * 3);
}

/// TC-187 U09: a base dimension with the same declaration name and shape as `L` but a different
/// owner, hence a different node key, is an incompatible dimension despite the resemblance.
#[trace("FR-014-AC-6", "TC-024")]
#[test]
fn tc_024_tc187_u09_a_foreign_dimension_key_is_ill_typed() {
    let mark = vectors_run();
    let run = agree_arithmetic(rt::UNLIMITED, Arithmetic::Add, (1, "m"), (1, "m_foreign"));
    assert_arithmetic_ill_typed("U09", &run);
    let Err(QuantityRefusal::IllTyped(refusal)) = run.0 else {
        unreachable!("asserted above")
    };
    assert_eq!(refusal.cause, rt::IllTypedCause::IncompatibleDimensions);
    assert_eq!(IllTyped::CODE, "ill_typed");
    // The control: the same shape under the one `L` key is accepted.
    let control = agree_arithmetic(rt::UNLIMITED, Arithmetic::Add, (1, "m"), (1, "m"));
    assert!(matches!(control.0, Ok(Outcome::Completed(_))));
    assert_vectors_since("TC-187 U09 foreign dimension key", mark, 2);
}

/// TC-187 U14: under zero value-size limits each incompatible or affine operation is refused.
#[trace("FR-014-AC-6", "TC-024")]
#[test]
fn tc_024_tc187_u14_static_refusals_remain_typed() {
    let zero = rt::unit_tuple([0; 5]);
    let mark = vectors_run();
    for (operation, left, right) in [
        (Arithmetic::Add, (1, "m"), (1, "s")),
        (Arithmetic::Add, (1, "degC"), (1, "s")),
        (Arithmetic::Add, (1, "degC"), (1, "degC")),
        (Arithmetic::Divide, (1, "degC"), (0, "degC")),
        (Arithmetic::Add, (1, "cm"), (1, "m")),
    ] {
        let run = agree_arithmetic(zero, operation, left, right);
        assert_arithmetic_ill_typed("U14", &run);
    }
    assert_vectors_since("TC-187 U14 static refusals", mark, 5);
}

/// TC-187 U20: the affine-by-composed-offset units `u1` and `u3` refuse arithmetic;
/// `u2`'s offsets compose to zero, so its sum is exact.
#[trace("FR-014-AC-6", "TC-024")]
#[test]
fn tc_024_tc187_u20_composed_offsets_decide_affinity() {
    let zero = rt::unit_tuple([0; 5]);
    let mark = vectors_run();
    let sum = agree_arithmetic(zero, Arithmetic::Add, (1, "u1"), (2, "u1"));
    assert_arithmetic_ill_typed("U20 u1 sum", &sum);
    let product = agree_arithmetic(zero, Arithmetic::Multiply, (1, "u3"), (1, "m"));
    assert_arithmetic_ill_typed("U20 u3 product", &product);

    let exact = agree_arithmetic(
        rt::unit_tuple([4, 0, 0, 2, 1]),
        Arithmetic::Add,
        (1, "u2"),
        (2, "u2"),
    );
    let (quantity, unit) = completed(&exact, "U20 u2 sum");
    assert_eq!(*quantity.magnitude(), rt::ratio(3, 1));
    let f = rt::fixture();
    assert_eq!(quantity.unit(), &f.unit("u2").id());
    assert_eq!(unit, f.unit("u2"));
    assert_vectors_since("TC-187 U20 affinity", mark, 3);
}

/// TC-187 U27: `1 cm / 0 cm` remains undefined under bounded execution.
#[trace("FR-014-AC-6", "TC-024")]
#[test]
fn tc_024_tc187_u27_division_by_zero_precedes_every_edge() {
    let mark = vectors_run();
    let undefined = agree_arithmetic(
        ValueLimits {
            unit_edges: 0,
            ..rt::UNLIMITED
        },
        Arithmetic::Divide,
        (1, "cm"),
        (0, "cm"),
    );
    assert!(matches!(
        undefined.0,
        Ok(Outcome::Stopped(filament_exact::Stop::Semantic(
            filament_exact::SemanticStop::Undefined(rt::Undefined::DivisionByZero)
        )))
    ));
    assert_vectors_since("TC-187 U27 division by zero", mark, 1);
}

/// The refusal cause of a graph admission that must fail.
fn admission_refusal(
    result: Result<rt::UnitGraph, rt::InvalidSemanticGraph>,
) -> rt::SemanticGraphCause {
    match result {
        Ok(_) => panic!("the unit graph was admitted"),
        Err(refusal) => {
            assert_eq!(rt::InvalidSemanticGraph::CODE, "invalid_semantic_graph");
            refusal.cause
        }
    }
}

fn node(n: u8) -> rt::NodeKey {
    rt::node_key("agreement-control", &n.to_string())
}

fn declaration(
    dimension: rt::NodeKey,
    target: Option<rt::NodeKey>,
    scale: rt::Rational,
) -> rt::UnitNode {
    rt::UnitNode::checked(
        dimension,
        target,
        scale,
        rt::ratio(0, 1),
        rt::NominalDeclaration::default(),
    )
    .unwrap()
}

/// TC-187 U06 and U11: the generated oracles take an already admitted unit graph, so these rows
/// have no generated oracle; they exercise FSV's public low-level graph boundary separately
/// from the compiler-admitted named fixtures. A zero scale and each broken topology of the `L` graph is refused
/// `invalid_semantic_graph`, with its typed cause, before a quantity can exist.
#[trace("FR-014-AC-6", "TC-024")]
#[test]
fn tc_024_tc187_u06_u11_unit_graph_admission_refuses_each_malformed_graph() {
    // The corpus fixture itself admits.
    assert!(rt::admit_graph(&support::GraphSpec::tc187()).is_ok());

    // U06: a unit with zero scale.
    let mut zero_scale = support::GraphSpec::tc187();
    zero_scale
        .units
        .push(support::unit("zero", "L", Some("m"), (0, 1), (0, 1)));
    let cause = admission_refusal(rt::admit_graph(&zero_scale).map(|fixture| fixture.graph));
    assert_eq!(cause, rt::SemanticGraphCause::ZeroScale);

    // U11, built through the fixture: a second targetless root under `L`.
    let mut two_roots = support::GraphSpec::tc187();
    two_roots.units.push(support::root("m_second_root", "L"));
    let cause = admission_refusal(rt::admit_graph(&two_roots).map(|fixture| fixture.graph));
    assert_eq!(cause, rt::SemanticGraphCause::DuplicateRoot);

    // U11 uses arbitrary test labels at the low-level boundary to form cycles,
    // omit a root that a target needs, or name a target that does not exist.
    let (length, time) = (node(1), node(2));
    let (a, b, root) = (node(10), node(11), node(12));
    let dimensions = || {
        std::collections::BTreeMap::from([
            (
                length.clone(),
                rt::DimensionNode::checked(vec![], rt::NominalDeclaration::default()).unwrap(),
            ),
            (
                time.clone(),
                rt::DimensionNode::checked(vec![], rt::NominalDeclaration::default()).unwrap(),
            ),
        ])
    };
    let one = || rt::ratio(1, 1);

    let cause = admission_refusal(rt::graph_from_nodes(
        &dimensions(),
        &std::collections::BTreeMap::from([
            (
                a.clone(),
                declaration(length.clone(), Some(b.clone()), one()),
            ),
            (
                b.clone(),
                declaration(length.clone(), Some(a.clone()), one()),
            ),
        ]),
    ));
    assert_eq!(cause, rt::SemanticGraphCause::MissingRoot);

    let cause = admission_refusal(rt::graph_from_nodes(
        &dimensions(),
        &std::collections::BTreeMap::from([
            (root.clone(), declaration(length.clone(), None, one())),
            (
                a.clone(),
                declaration(length.clone(), Some(b.clone()), one()),
            ),
        ]),
    ));
    assert_eq!(cause, rt::SemanticGraphCause::UnknownTarget);

    let cause = admission_refusal(rt::graph_from_nodes(
        &dimensions(),
        &std::collections::BTreeMap::from([
            (root.clone(), declaration(time.clone(), None, one())),
            (b.clone(), declaration(length.clone(), None, one())),
            (
                a.clone(),
                declaration(length.clone(), Some(root.clone()), one()),
            ),
        ]),
    ));
    assert_eq!(cause, rt::SemanticGraphCause::CrossDimensionTarget);

    let cause = admission_refusal(rt::graph_from_nodes(
        &dimensions(),
        &std::collections::BTreeMap::from([
            (root.clone(), declaration(length.clone(), None, one())),
            (
                a.clone(),
                declaration(length.clone(), Some(a.clone()), one()),
            ),
        ]),
    ));
    assert_eq!(cause, rt::SemanticGraphCause::TargetCycle);
}

/// The TC-193 class matrix patterns of `IeeeWidth::ALL[width]`.
fn classes(width: usize) -> Vec<u64> {
    let (exponent_bits, fraction_bits): (u32, u32) = if width == 0 { (8, 23) } else { (11, 52) };
    let sign = 1_u64 << (exponent_bits + fraction_bits);
    let exponent = ((1_u64 << exponent_bits) - 1) << fraction_bits;
    let fraction = (1_u64 << fraction_bits) - 1;
    let quiet = 1_u64 << (fraction_bits - 1);
    let one = ((1_u64 << (exponent_bits - 1)) - 1) << fraction_bits;
    let three = one + (1 << fraction_bits) + quiet;
    let max = exponent - (1 << fraction_bits) + fraction;
    [
        0,
        1,
        fraction,
        1 << fraction_bits,
        max,
        one,
        three,
        exponent,
    ]
    .into_iter()
    .flat_map(|bits| [bits, bits | sign])
    .chain([
        exponent | 1,
        sign | exponent | 2,
        exponent | quiet | 3,
        sign | exponent | quiet,
    ])
    .collect()
}

#[trace("FR-014-AC-6", "TC-024")]
#[test]
fn tc_024_tc193_ieee_oracles_agree() {
    let (narrow, wide) = (classes(0), classes(1));
    let mut vectors = 0_usize;
    for a in &narrow {
        for b in &narrow {
            agree2! {
                limits: UNLIMITED,
                setup: { let (x, y) = (ieee(0, *a), ieee(0, *b)); },
                direct: |bounds, storage| (
                    evaluate_ieee(IeeeOperation::Add(x, y), RoundingMode::NearestEven, bounds, storage),
                    evaluate_ieee(IeeeOperation::Subtract(x, y), RoundingMode::NearestEven, bounds, storage),
                    compare_ieee(IeeeComparison::NumericEqual, x, y, bounds, storage),
                ),
                generated: |bounds, storage| (
                    typed(binary32_add(x, y, bounds, storage)),
                    typed(binary32_subtract(x, y, bounds, storage)),
                    typed(binary32_numeric_equal(x, y, bounds, storage)),
                ),
            };
            vectors += 3;
        }
    }
    for a in &wide {
        for b in &wide {
            agree2! {
                limits: UNLIMITED,
                setup: { let (x, y) = (ieee(1, *a), ieee(1, *b)); },
                direct: |bounds, storage| (
                    evaluate_ieee(IeeeOperation::Divide(x, y), RoundingMode::TowardZero, bounds, storage),
                    evaluate_ieee(IeeeOperation::Multiply(x, y), RoundingMode::TowardPositive, bounds, storage),
                    compare_ieee(IeeeComparison::TotalOrder, x, y, bounds, storage),
                    compare_ieee(IeeeComparison::BitIdentical, x, y, bounds, storage),
                ),
                generated: |bounds, storage| (
                    typed(binary64_divide(x, y, bounds, storage)),
                    typed(binary64_multiply(x, y, bounds, storage)),
                    typed(binary64_total_order(x, y, bounds, storage)),
                    typed(binary64_bit_identical(x, y, bounds, storage)),
                ),
            };
            vectors += 4;
        }
        agree2! {
            limits: UNLIMITED,
            setup: { let x = ieee(1, *a); },
            direct: |bounds, storage| convert_ieee_width(x, IeeeWidth::Binary32, RoundingMode::NearestEven, bounds, storage),
            generated: |bounds, storage| done(narrow_to_binary32(x, bounds, storage)),
        };
        vectors += 1;
    }
    assert_rows_agreed(&[("TC-193 class-matrix vectors", vectors)]);
    assert_eq!(vectors, 3 * 20 * 20 + 4 * 20 * 20 + 20);

    // F21 zero sums and F09 under NearestEven, then the F31 narrowing tuples.
    let mut named = 0_usize;
    for (a, b, (i, o)) in [
        (0x0000_0000, 0x0000_0000, (32, 1)),
        (0x3f80_0000, 0x3380_0000, (31, 1)),
    ] {
        agree2! {
            limits: ieee_limits(i, o),
            setup: { let (x, y) = (f32v(a), f32v(b)); },
            direct: |bounds, storage| evaluate_ieee(IeeeOperation::Add(x, y), RoundingMode::NearestEven, bounds, storage),
            generated: |bounds, storage| typed(binary32_add(x, y, bounds, storage)),
        };
        named += 1;
    }
    named = 2;
    assert_rows_agreed(&[("TC-193 tabled tuples", named)]);
    assert_eq!(named, 2);
    println!("TC-193 agreement: {vectors} class-matrix vectors, {named} tabled tuples");
}

#[trace("FR-014-AC-9", "TC-024")]
#[test]
fn tc_024_operand_width_mismatch_is_a_typed_stop() {
    use filament_exact::{Bounds, Cancel, IeeeValue, StorageBudget, StorageClass, ValueLimits};
    let bounds = Bounds::new(
        ValueLimits {
            integer_bits: u64::MAX,
            decimal_digits: u64::MAX,
            scale_expansion: u64::MAX,
            text_input_bytes: u64::MAX,
            text_scalars: u64::MAX,
            normalized_scalars: u64::MAX,
            unit_edges: u64::MAX,
            value_occurrences: u64::MAX,
        },
        Cancel::new(),
    );
    let storage = StorageBudget::new(StorageClass::Workspace, u64::MAX);
    let (narrow, wide) = (IeeeValue::binary32(0), IeeeValue::binary64(0));
    assert_eq!(
        binary32_add(narrow, wide, &bounds, &storage),
        Err(OracleStop::OperandWidth)
    );
    assert_eq!(
        binary64_total_order(narrow, wide, &bounds, &storage),
        Err(OracleStop::OperandWidth)
    );
    assert_eq!(
        narrow_to_binary32(narrow, &bounds, &storage),
        Err(OracleStop::OperandWidth)
    );
}

#[trace("FR-014-AC-6", "TC-024")]
#[test]
fn tc_024_no_vector_here_has_an_authority_leg_and_all_agree_with_direct_runtime() {
    let mut vectors = 0_usize;
    for a in -20_i128..=20 {
        agree2! {
            limits: UNLIMITED,
            setup: { let a = int(a); let domain = bounded_domain(-8, 7); },
            direct: |bounds, storage| evaluate_integer_arithmetic(IntegerArithmetic::Negate(&a), as_bound(&domain), bounds, storage),
            generated: |bounds, storage| done(integer_negate(&a, bounds, storage)),
        };
        vectors += 1;
        for b in -20_i128..=20 {
            agree2! {
                limits: UNLIMITED,
                setup: { let (a, b) = (int(a), int(b)); },
                direct: |bounds, storage| (
                    evaluate_integer_arithmetic(IntegerArithmetic::Add(&a, &b), as_bound(&wide()), bounds, storage),
                    evaluate_integer_arithmetic(IntegerArithmetic::Subtract(&a, &b), as_bound(&wide()), bounds, storage),
                    evaluate_integer_arithmetic(IntegerArithmetic::Multiply(&a, &b), as_bound(&wide()), bounds, storage),
                    {
                        let (da, db) = (whole(&a), whole(&b));
                        evaluate_rational_arithmetic(RationalArithmetic::Divide(&da, &db), Some(&wide_rational()), bounds, storage)
                    },
                ),
                generated: |bounds, storage| (
                    done(integer_add(&a, &b, bounds, storage)),
                    done(integer_subtract(&a, &b, bounds, storage)),
                    done(integer_multiply(&a, &b, bounds, storage)),
                    done(integer_divide(&a, &b, bounds, storage)),
                ),
            };
            agree2! {
                limits: UNLIMITED,
                setup: { let (a, b) = (int(a), int(b)); },
                direct: |bounds, storage| (
                    order_numbers(OrderingOperator::Less, OrderedOperands::Integers(&a, &b), bounds, storage),
                    order_numbers(OrderingOperator::LessOrEqual, OrderedOperands::Integers(&a, &b), bounds, storage),
                    order_numbers(OrderingOperator::GreaterOrEqual, OrderedOperands::Integers(&a, &b), bounds, storage),
                ),
                generated: |bounds, storage| (
                    done(integer_less(&a, &b, bounds, storage)),
                    done(integer_at_most(&a, &b, bounds, storage)),
                    done(integer_at_least(&a, &b, bounds, storage)),
                ),
            };
            vectors += 7;
        }
    }
    let rationals = (-6_i64..=6)
        .flat_map(|n| (1_i64..=3).map(move |d| (n, d)))
        .collect::<Vec<_>>();
    for (ln, ld) in &rationals {
        agree2! {
            limits: UNLIMITED,
            setup: { let a = ratio(*ln, *ld); },
            direct: |bounds, storage| evaluate_rational_arithmetic(RationalArithmetic::Negate(&a), Some(&wide_rational()), bounds, storage),
            generated: |bounds, storage| done(rational_negate(&a, bounds, storage)),
        };
        vectors += 1;
        for (rn, rd) in &rationals {
            agree2! {
                limits: UNLIMITED,
                setup: {
                    let (a, b) = (ratio(*ln, *ld), ratio(*rn, *rd));
                    let domain = rational_domain((-10, 10), (1, 4));
                },
                direct: |bounds, storage| (
                    evaluate_rational_arithmetic(RationalArithmetic::Add(&a, &b), Some(&wide_rational()), bounds, storage),
                    evaluate_rational_arithmetic(RationalArithmetic::Subtract(&a, &b), Some(&wide_rational()), bounds, storage),
                    evaluate_rational_arithmetic(RationalArithmetic::Multiply(&a, &b), Some(&wide_rational()), bounds, storage),
                    evaluate_rational_arithmetic(RationalArithmetic::Divide(&a, &b), Some(&domain), bounds, storage),
                    order_numbers(OrderingOperator::Greater, OrderedOperands::Rationals(&a, &b), bounds, storage),
                ),
                generated: |bounds, storage| (
                    done(rational_add(&a, &b, bounds, storage)),
                    done(rational_subtract(&a, &b, bounds, storage)),
                    done(rational_multiply(&a, &b, bounds, storage)),
                    done(rational_divide(&a, &b, bounds, storage)),
                    done(rational_greater(&a, &b, bounds, storage)),
                ),
            };
            vectors += 5;
        }
    }
    assert_rows_agreed(&[("runtime-only vectors", vectors)]);
    assert_eq!(vectors, 41 + 7 * 41 * 41 + 39 + 5 * 39 * 39);
    println!("runtime-only agreement (no authority leg): {vectors} vectors");
}

/// Adapt the direct runtime conversion outcome to the oracle's quantity result.
fn direct_conversion(
    source: UnitQuantity<'_>,
    unit: &IdentifiedUnit,
    bounds: &Bounds,
    storage: &StorageBudget,
) -> Result<Outcome<Quantity>, IllTyped> {
    rt::convert_quantity(
        source,
        unit.unit(),
        &rt::QuantityTarget::Exact,
        bounds,
        storage,
    )
    .map(|outcome| match outcome {
        Outcome::Completed(converted) => {
            let rt::ConvertedValue::Exact(value) = converted.value() else {
                panic!("exact target")
            };
            Outcome::Completed(Quantity::new(rt::copy_rational(value), unit.id()))
        }
        Outcome::Stopped(reason) => Outcome::Stopped(reason),
    })
}

fn conversion_fixture() -> rt::Fixture {
    static FIXTURE: std::sync::OnceLock<rt::Fixture> = std::sync::OnceLock::new();
    FIXTURE
        .get_or_init(|| rt::named_fixture(&support::GraphSpec::conversions()))
        .copied()
}

fn compound_source(f: &mut rt::Fixture, magnitude: i64, terms: &[(&str, i64)]) -> Quantity {
    use filament_semantic_value::quantity::{result_unit, UnitOperation};
    fn combine(
        operation: UnitOperation,
        left: &rt::QuantityUnit,
        right: &rt::QuantityUnit,
    ) -> rt::QuantityUnit {
        rt::unlimited(|b, s| result_unit(operation, left, right, b, s).unwrap().unwrap())
    }
    let root = f.unit("m");
    let mut unit = combine(UnitOperation::Divide, root.unit(), root.unit());
    for (name, exponent) in terms {
        let operand = f.unit(name);
        let operation = if *exponent < 0 {
            UnitOperation::Divide
        } else {
            UnitOperation::Multiply
        };
        for _ in 0..exponent.unsigned_abs() {
            unit = combine(operation, &unit, operand.unit());
        }
    }
    let id = rt::unlimited(|b, s| f.units.insert(unit, b, s).unwrap())
        .expect("record owner-identified compound unit");
    Quantity::new(rt::ratio(magnitude, 1), id)
}

fn agree_conversion(
    bounds: ValueLimits,
    source: UnitQuantity<'_>,
    unit: &IdentifiedUnit,
) -> QuantityRun<Quantity> {
    note_vector();
    agree2! {
        limits: bounds,
        setup: {},
        direct: |bounds, storage| direct_conversion(source, unit, bounds, storage),
        generated: |bounds, storage| typed(quantity_convert(source, unit, bounds, storage)),
    };
    (rt::with_owners(bounds, |limits, storage| {
        direct_conversion(source, unit, limits, storage)
    }),)
}

/// FSpec TC-187 U01/U04/U09b/U10/U15/U22/U25(second)/U26 value-bound cases.
#[trace("FR-014-AC-6", "FR-014-AC-48", "FR-014-AC-50", "TC-024")]
#[test]
fn exact_quantity_conversion_vectors_agree() {
    let before = vectors_run();
    let mut f = conversion_fixture();
    for (row, source, target, bounds, expected) in [
        (
            "U01",
            f.qi(250, "cm"),
            "m",
            rt::UNLIMITED,
            Some(rt::ratio(5, 2)),
        ),
        (
            "U04 C",
            f.qi(0, "degC"),
            "K",
            rt::UNLIMITED,
            Some(rt::ratio(5463, 20)),
        ),
        (
            "U04 F",
            f.qi(32, "degF"),
            "K",
            rt::UNLIMITED,
            Some(rt::ratio(5463, 20)),
        ),
        (
            "U09b",
            f.qi(1, "m_alias"),
            "m",
            rt::UNLIMITED,
            Some(rt::ratio(1, 1)),
        ),
        (
            "U10",
            f.qi(100, "cm"),
            "m",
            rt::unit_tuple([8, 0, 0, 1, 1]),
            Some(rt::ratio(1, 1)),
        ),
        (
            "U15",
            f.qi(1, "in"),
            "cm",
            rt::unit_tuple([15, 0, 2, 2, 1]),
            Some(rt::ratio(127, 50)),
        ),
        (
            "U15 denied edge",
            f.qi(1, "in"),
            "cm",
            rt::unit_tuple([15, 0, 2, 1, 1]),
            None,
        ),
        (
            "U22 m2",
            compound_source(&mut f, 4, &[("m", 2)]),
            "m2",
            rt::unit_tuple([17, 0, 0, 1, 1]),
            Some(rt::ratio(4, 1)),
        ),
        (
            "U22 cm2",
            compound_source(&mut f, 4, &[("m", 2)]),
            "cm2",
            rt::unit_tuple([17, 0, 0, 1, 1]),
            Some(rt::ratio(40000, 1)),
        ),
        (
            "U22 cm2 at 16",
            compound_source(&mut f, 4, &[("m", 2)]),
            "cm2",
            rt::unit_tuple([16, 0, 0, 1, 1]),
            Some(rt::ratio(40000, 1)),
        ),
        (
            "U22 denied bits",
            compound_source(&mut f, 4, &[("m", 2)]),
            "cm2",
            rt::unit_tuple([15, 0, 0, 1, 1]),
            None,
        ),
        (
            "U25 second",
            compound_source(&mut f, 1, &[("kg", 1), ("m", 2), ("s", -2)]),
            "J",
            rt::UNLIMITED,
            Some(rt::ratio(1, 1)),
        ),
        (
            "U26",
            f.qi(1, "u2"),
            "u1",
            rt::unit_tuple([6, 0, 0, 3, 1]),
            Some(rt::ratio(-9, 1)),
        ),
        (
            "U26 denied edge",
            f.qi(1, "u2"),
            "u1",
            rt::unit_tuple([6, 0, 0, 2, 1]),
            None,
        ),
    ] {
        let unit = f.unit(target);
        let run = agree_conversion(bounds, f.resolve(&source), &unit);
        if let Some(value) = expected {
            assert_eq!(
                run.0,
                Ok(Outcome::Completed(Quantity::new(value, unit.id()))),
                "{row}"
            );
        } else {
            match row {
                "U15 denied edge" => assert!(
                    matches!(
                        run.0,
                        Ok(Outcome::Stopped(rt::Stop::ValueLimit {
                            limit: rt::LimitKind::UnitEdges,
                            bound: 1,
                            ..
                        }))
                    ),
                    "{row}: {run:?}"
                ),
                "U22 denied bits" => assert!(
                    matches!(
                        run.0,
                        Ok(Outcome::Stopped(rt::Stop::ValueLimit {
                            limit: rt::LimitKind::IntegerBits,
                            bound: 15,
                            ..
                        }))
                    ),
                    "{row}: {run:?}"
                ),
                "U26 denied edge" => assert!(
                    matches!(
                        run.0,
                        Ok(Outcome::Stopped(rt::Stop::ValueLimit {
                            limit: rt::LimitKind::UnitEdges,
                            bound: 2,
                            ..
                        }))
                    ),
                    "{row}: {run:?}"
                ),
                _ => panic!("unexpected stopped row {row}"),
            }
        }
    }
    note_vector();
    let source = f.qi(250, "cm");
    let unit = f.unit("m");
    let one = f.qi(1, "m");
    agree2! {
        limits: rt::UNLIMITED,
        setup: {},
        direct: |bounds, storage| {
            let conversion = direct_conversion(f.resolve(&source), &unit, bounds, storage);
            let addition = match &conversion {
                Ok(Outcome::Completed(converted)) => {
                    let mut scope = rt::UnitScope::new(&f.units);
                    rt::form(&mut scope, &unit);
                    Some(rt::evaluate_quantity_unit(rt::QuantityOperation::Add(scope.resolve(converted).unwrap(), scope.resolve(&one).unwrap()), bounds, storage))
                }
                _ => None,
            };
            (conversion, addition)
        },
        generated: |bounds, storage| {
            let conversion = typed(quantity_convert(f.resolve(&source), &unit, bounds, storage));
            let addition = match &conversion {
                Ok(Outcome::Completed(converted)) => {
                    let mut scope = rt::UnitScope::new(&f.units);
                    rt::form(&mut scope, &unit);
                    Some(quantity_typed(quantity_add(scope.resolve(converted).unwrap(), scope.resolve(&one).unwrap(), bounds, storage)))
                }
                _ => None,
            };
            (conversion, addition)
        },
    };
    let (sum, result_unit) = rt::with_owners(rt::UNLIMITED, |bounds, storage| {
        let converted = quantity_convert(f.resolve(&source), &unit, bounds, storage)
            .unwrap()
            .completed()
            .unwrap();
        let mut scope = rt::UnitScope::new(&f.units);
        rt::form(&mut scope, &unit);
        quantity_add(
            scope.resolve(&converted).unwrap(),
            scope.resolve(&one).unwrap(),
            bounds,
            storage,
        )
        .unwrap()
        .completed()
        .unwrap()
    });
    assert_eq!(sum, f.q(rt::ratio(7, 2), "m"));
    assert_eq!(result_unit, unit);
    assert_ne!(
        f.unit("m_alias"),
        f.unit("m"),
        "U09b preserves distinct source identity"
    );
    let final_denial = agree_conversion(
        rt::unit_tuple([8, 0, 1, 1, 0]),
        f.resolve(&f.qi(100, "cm")),
        &f.unit("m"),
    );
    assert!(matches!(
        final_denial.0,
        Ok(Outcome::Stopped(rt::Stop::ValueLimit {
            limit: rt::LimitKind::ValueOccurrences,
            bound: 0,
            ..
        }))
    ));
    assert_eq!(vectors_run() - before, 16, "every conversion row ran");
}

/// Dimension identity mismatches remain typed refusals under bounded execution.
#[trace("FR-014-AC-49", "TC-024")]
#[test]
fn quantity_conversion_dimension_mismatches_remain_typed() {
    let before = vectors_run();
    let mut f = conversion_fixture();
    for (row, source, target) in [
        ("m to s", f.qi(1, "m"), "s"),
        ("U09", f.qi(1, "m_foreign"), "m"),
        ("U22 nominal", f.qi(1, "N_m"), "J"),
        (
            "compound to m",
            compound_source(&mut f, 4, &[("m", 2)]),
            "m",
        ),
    ] {
        let unit = f.unit(target);
        let run = agree_conversion(rt::UNLIMITED, f.resolve(&source), &unit);
        assert_ill_typed(row, &run);
    }
    assert_eq!(vectors_run() - before, 4);
}

fn assert_ill_typed(row: &str, run: &QuantityRun<Quantity>) {
    assert!(
        matches!(run.0, Err(IllTyped { .. })),
        "{row}: expected typed refusal: {:?}",
        run.0
    );
}

/// AC52's paired carrier is retained on stops and feeds later owner-resolved operations.
#[trace("FR-014-AC-52", "TC-024")]
#[test]
fn quantity_paired_unit_metadata_survives_stops_and_feeds_following_operations() {
    let f = rt::fixture();
    let a = f.qi(2, "m");
    let b = f.qi(3, "s");
    let bounds = Bounds::new(rt::unit_tuple([0; 5]), Cancel::new());
    let storage = StorageBudget::new(StorageClass::Workspace, u64::MAX);
    let stopped = quantity_typed(quantity_multiply(
        f.resolve(&a),
        f.resolve(&b),
        &bounds,
        &storage,
    ))
    .unwrap();
    let reference = rt::evaluate_quantity_unit(
        rt::QuantityOperation::Multiply(f.resolve(&a), f.resolve(&b)),
        &bounds,
        &storage,
    )
    .unwrap();
    assert_eq!(
        stopped, reference,
        "the bounded stop is the owner's own stop"
    );
    assert!(matches!(
        stopped,
        Outcome::Stopped(rt::Stop::ValueLimit { .. })
    ));

    let mut scope = rt::UnitScope::new(&f.units);
    let bounds = Bounds::new(rt::UNLIMITED, Cancel::new());
    let storage = StorageBudget::new(StorageClass::Workspace, u64::MAX);
    let (product, product_unit) = quantity_typed(quantity_multiply(
        scope.resolve(&a).unwrap(),
        scope.resolve(&b).unwrap(),
        &bounds,
        &storage,
    ))
    .unwrap()
    .completed()
    .expect("genuine product completes");
    assert_eq!(product.unit(), &product_unit.id());
    assert!(
        scope.resolve(&product).is_none(),
        "the compound result needs its returned metadata"
    );
    rt::form(&mut scope, &product_unit);
    let (quotient, quotient_unit) = quantity_typed(quantity_divide(
        scope.resolve(&product).unwrap(),
        scope.resolve(&b).unwrap(),
        &bounds,
        &storage,
    ))
    .unwrap()
    .completed()
    .unwrap();
    assert_eq!(*quotient.magnitude(), rt::ratio(2, 1));
    assert_eq!(quotient.unit(), &quotient_unit.id());
    rt::form(&mut scope, &quotient_unit);
    let (square, square_unit) = quantity_typed(quantity_power(
        scope.resolve(&quotient).unwrap(),
        &rt::int(2),
        &bounds,
        &storage,
    ))
    .unwrap()
    .completed()
    .unwrap();
    assert_eq!(*square.magnitude(), rt::ratio(4, 1));
    assert_eq!(square.unit(), &square_unit.id());
    rt::form(&mut scope, &square_unit);
    assert!(scope.resolve(&square).is_some());

    let cause = quantity_typed(quantity_add(
        f.resolve(&a),
        f.resolve(&b),
        &bounds,
        &storage,
    ))
    .unwrap_err();
    assert_eq!(
        cause,
        QuantityRefusal::IllTyped(IllTyped {
            cause: rt::IllTypedCause::IncompatibleDimensions
        })
    );
}
