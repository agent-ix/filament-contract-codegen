// SPDX-License-Identifier: AGPL-3.0-or-later

use filament_contract_model::{CheckedOccurrenceRole, SelectedExactIdentities};
use filament_exact::{
    Bounds, Cancel, IeeeValue, Integer, Rational, StorageBudget, StorageClass, Timestamp, Uuid,
    Value, ValueLimits,
};
use fsl_proof_ir::rule::RuleKind;
use fsl_proof_ir::term::{Bounds as ProofBounds, Invocation, MemberOrigin, Occurrence};
use fsl_proof_ir::transport;
use ix_trace_rs::trace;

use super::super::{prepare, KaniMaterial, MaterialError, SourceReadTypes, SourceSelection};
use super::{compiled_function, NativeDeclarations};
use crate::core::physical_layout::{LayoutError, Word};

enum RefusedDraw<const N: usize> {
    Domain { words: [Word; N], position: usize },
    Noncanonical([Word; N]),
}

fn scalar_scope() -> (Bounds, StorageBudget) {
    let bounds = Bounds::new(
        ValueLimits {
            integer_bits: 4096,
            decimal_digits: 4096,
            scale_expansion: 4096,
            text_input_bytes: 1 << 20,
            text_scalars: 1 << 20,
            normalized_scalars: 1 << 20,
            unit_edges: 1 << 20,
            value_occurrences: 1 << 20,
        },
        Cancel::default(),
    );
    (bounds, StorageBudget::new(StorageClass::Workspace, 1 << 24))
}

fn check_scalar<const N: usize>(
    native_type: &str,
    cases: &[(Value, [Word; N])],
    refused: &[RefusedDraw<N>],
    bounds: &Bounds,
    storage: &StorageBudget,
) {
    let native = format!(
        "language \"ix:native\" edition \"1-draft\";\n\
         profile v = \"filament.value.complete/v1\";\n\
         function probe using v(a: {native_type}): Boolean pure {{ a = a }}\n"
    );
    let package = compiled_function(&native, bounds, storage);
    let declaration = package
        .resolved_graph()
        .nodes
        .iter()
        .find(|node| {
            node.declaration
                .as_ref()
                .is_some_and(|decl| decl.qualified_name == [Box::<str>::from("probe")])
        })
        .expect("the checked scalar function declaration");
    let selected = declaration
        .occurrences
        .iter()
        .find(|occurrence| occurrence.role == CheckedOccurrenceRole::Declaration)
        .expect("the original scalar declaration occurrence");
    let original = Occurrence::from_checked(&package, &declaration.node_id, selected).unwrap();
    let scope = ProofBounds::admit(Box::new([]), Box::new([]), 0, None).unwrap();
    let invocation = Invocation::<(), ()>::InputsOnly;
    let declarations = NativeDeclarations(SelectedExactIdentities::default());
    let types = SourceReadTypes::project(
        SourceSelection {
            original,
            origin: MemberOrigin::Function(original),
            rule: RuleKind::Function,
            scope: &scope,
            invocation: &invocation,
        },
        &declarations,
        bounds,
        storage,
    )
    .expect("the original scalar binding projects");
    let source = types
        .member()
        .expect("the scalar retains its original binding");
    let prepared = prepare(&source, bounds, storage).expect("FSL seals the scalar member");
    let material = KaniMaterial::admit(&prepared)
        .unwrap_or_else(|error| panic!("the {native_type} material admits: {error:?}"));
    let program = material.program();
    let [entry, goal] = program.read_site_ids() else {
        panic!("one scalar input and one Boolean goal for {native_type}");
    };
    let shape = program.site(*entry).unwrap().shape();
    let plan = material.plan();
    let manifest = plan.manifest().collect::<Vec<_>>();
    assert_eq!(manifest[0].0.site(), *entry, "{native_type}");
    assert_eq!(manifest[0].1.draw, Some(0..N), "{native_type}");
    assert_eq!(manifest[1].0.site(), *goal, "{native_type}");
    assert_eq!(manifest[1].1.draw, None, "{native_type}");

    let mut rust = String::new();
    plan.write_draws(&mut rust).expect("the scalar draw emits");
    assert_eq!(rust.matches("kani::any()").count(), N, "{native_type}");
    for position in 0..N {
        assert!(
            rust.contains(&format!("let cg_draw_{position}: i64 = kani::any();")),
            "{native_type} at physical position {position}"
        );
    }

    let mut previous = None;
    for (value, expected_words) in cases {
        let mut words = [Word::Boolean(true); N];
        plan.observe(program, *entry, value, &mut words)
            .expect("the original scalar observation encodes");
        assert_eq!(&words, expected_words, "{native_type} for {value:?}");
        let playback = plan.validate_playback(&words).expect("the draw is valid");
        let rebuilt = plan
            .reify_draw(program, *entry, playback)
            .expect("playback restores the scalar observation");
        let expected = transport::admit(program, shape, value, bounds, storage).unwrap();
        let actual = transport::admit(program, shape, &rebuilt, bounds, storage).unwrap();
        assert!(expected.same_observation(&actual, bounds, storage).unwrap());
        if let Some(previous) = previous {
            let previous = transport::admit(program, shape, previous, bounds, storage).unwrap();
            assert!(
                !previous.same_observation(&actual, bounds, storage).unwrap(),
                "{native_type} transport retains distinguishable values"
            );
        }
        previous = Some(value);
        let mut canonical = [Word::Boolean(true); N];
        plan.observe(program, *entry, &rebuilt, &mut canonical)
            .expect("the rebuilt value encodes to the original draw");
        assert_eq!(canonical, words, "{native_type}");
    }

    let mut wrong_primitive = cases[0].1;
    wrong_primitive[0] = Word::Boolean(false);
    assert!(matches!(
        plan.validate_playback(&wrong_primitive),
        Err(MaterialError::SiteLayout { site, cause: LayoutError::Primitive { position: 0 } })
            if site == *entry
    ));
    for draw in refused {
        match draw {
            RefusedDraw::Domain { words, position } => assert!(matches!(
                plan.validate_playback(words),
                Err(MaterialError::SiteLayout { site, cause: LayoutError::Domain { position: actual } })
                    if site == *entry && actual == *position
            )),
            RefusedDraw::Noncanonical(words) => {
                let playback = plan
                    .validate_playback(words)
                    .expect("each word fits its lane before structural admission");
                assert!(matches!(
                    plan.reify_draw(program, *entry, playback),
                    Err(MaterialError::NoncanonicalSite(site)) if site == *entry
                ));
            }
        }
    }
}

#[trace("FR-060-AC-2", "FR-060-AC-4")]
#[test]
fn checked_rational_lanes_preserve_reduced_pairs_and_reject_other_spellings() {
    let (bounds, storage) = scalar_scope();
    let pair = |numerator: i64, denominator: i64| {
        (
            Value::Rational(
                Rational::from_parts(
                    &Integer::from(numerator),
                    &Integer::from(denominator),
                    &bounds,
                    &storage,
                )
                .expect("the reduced test fraction"),
            ),
            [Word::I64(numerator), Word::I64(denominator)],
        )
    };
    check_scalar(
        "Rational[-8, 8; 1, 8]",
        &[pair(-8, 1), pair(-3, 4), pair(0, 1), pair(7, 8), pair(8, 1)],
        &[
            RefusedDraw::Domain {
                words: [Word::I64(-3), Word::I64(0)],
                position: 1,
            },
            RefusedDraw::Noncanonical([Word::I64(-6), Word::I64(8)]),
            RefusedDraw::Noncanonical([Word::I64(0), Word::I64(8)]),
        ],
        &bounds,
        &storage,
    );
}

#[trace("FR-060-AC-2", "FR-060-AC-3", "FR-060-AC-4")]
#[test]
fn checked_ieee_lanes_retain_width_signed_zero_and_nan_payloads() {
    let (bounds, storage) = scalar_scope();
    let binary32 = [0, 0x8000_0000, 0x7fc0_0011, 0xff80_0012].map(|bits| {
        (
            Value::Float(IeeeValue::binary32(bits)),
            [Word::I64(i64::from(bits))],
        )
    });
    check_scalar(
        "Float32[nearest-even]",
        &binary32,
        &[RefusedDraw::Domain {
            words: [Word::I64(0x1_0000_0000)],
            position: 0,
        }],
        &bounds,
        &storage,
    );
    let binary64 = [
        0_u64,
        0x8000_0000_0000_0000,
        0x7ff8_0000_0000_0011,
        0xfff0_0000_0000_0012,
    ]
    .map(|bits| {
        (
            Value::Float(IeeeValue::binary64(bits)),
            [Word::I64(bits.cast_signed())],
        )
    });
    check_scalar("Float64[nearest-even]", &binary64, &[], &bounds, &storage);

    for cases in [&binary32, &binary64] {
        let positive_zero = &cases[0].0;
        let negative_zero = &cases[1].0;
        let nan = &cases[2].0;
        assert_eq!(
            filament_exact::planned_equality(positive_zero, negative_zero, &bounds, &storage)
                .completed(),
            Some(true)
        );
        assert_eq!(
            filament_exact::planned_equality(nan, nan, &bounds, &storage).completed(),
            Some(false)
        );
        assert_eq!(
            filament_exact::compare_keys(positive_zero, negative_zero, &bounds, &storage).unwrap(),
            None
        );
    }
}

#[trace("FR-060-AC-2", "FR-060-AC-4")]
#[test]
fn checked_uuid_lanes_keep_both_network_order_words() {
    let (bounds, storage) = scalar_scope();
    let value = |text| Value::Uuid(Uuid::from_canonical_text(text).unwrap());
    let first = Word::I64(0x0011_2233_4455_6677);
    check_scalar(
        "UUID",
        &[
            (
                value("00112233-4455-6677-8899-aabbccddeeff"),
                [first, Word::I64(0x8899_aabb_ccdd_eeff_u64.cast_signed())],
            ),
            (
                value("00112233-4455-6677-8899-aabbccddeefe"),
                [first, Word::I64(0x8899_aabb_ccdd_eefe_u64.cast_signed())],
            ),
        ],
        &[],
        &bounds,
        &storage,
    );
}

#[trace("FR-060-AC-2", "FR-060-AC-4")]
#[test]
fn checked_timestamp_lanes_replay_the_full_signed_nanosecond_range() {
    let (bounds, storage) = scalar_scope();
    let value =
        |text| Value::Timestamp(Timestamp::from_canonical_text(text, &bounds, &storage).unwrap());
    check_scalar(
        "Timestamp",
        &[
            (
                value("-170141183460469231731687303715884105728"),
                [Word::I64(0), Word::I64(i64::MIN)],
            ),
            (value("-1"), [Word::I64(-1), Word::I64(-1)]),
            (value("0"), [Word::I64(0), Word::I64(0)]),
            (
                value("170141183460469231731687303715884105727"),
                [Word::I64(-1), Word::I64(i64::MAX)],
            ),
        ],
        &[],
        &bounds,
        &storage,
    );
}
