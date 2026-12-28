// SPDX-License-Identifier: AGPL-3.0-or-later

use filament_exact::{
    admit_text, CardinalityBound, Decimal, Integer, JsonObject, Outcome, TextPayload, TextProfile,
    TextType,
};
use fsl_proof_ir::shape::Size;

use super::*;

include!("string_draw.rs");

#[test]
fn native_scalar_material_costs_follow_authored_plan_spans() {
    let bounds = Bounds::new(limits(64), Cancel::default());
    let storage = StorageBudget::new(StorageClass::Workspace, 1 << 24);
    for (name, parameters) in [
        ("Boolean", "flag: Boolean"),
        ("Integer", "amount: Int[0, 255]"),
        ("String", "name: String"),
        ("Bytes", "blob: Bytes"),
        ("JsonObject", "doc: JsonObject"),
    ] {
        with_native_reads(parameters, &bounds, &storage, |_, plan| {
            let physical_words: usize = plan
                .manifest()
                .filter(|(_, layout)| layout.draw.is_some())
                .map(|(_, layout)| layout.physical.slots().lanes().len())
                .sum();
            let measured_draw_lanes = plan.draw_lanes().count();
            assert_eq!(
                measured_draw_lanes,
                plan.draw_count(),
                "the authored one-input draw span must match active material lanes"
            );
            eprintln!(
                "native-material-cost shape={name} draw_lanes={measured_draw_lanes} physical_words={physical_words}",
            );
        });
    }
}

pub(in crate::core::proof_material) fn with_native_reads(
    parameters: &str,
    bounds: &Bounds,
    storage: &StorageBudget,
    check: impl for<'a> FnOnce(
        &Program<'a>,
        &KaniMaterial<'_, 'a, CheckedSource<'a, SourceNominals<'a>, (), ()>, (), ()>,
    ),
) {
    with_authored_reads("", parameters, bounds, storage, check);
}

pub(super) fn with_authored_reads(
    declarations: &str,
    parameters: &str,
    bounds: &Bounds,
    storage: &StorageBudget,
    check: impl for<'a> FnOnce(
        &Program<'a>,
        &KaniMaterial<'_, 'a, CheckedSource<'a, SourceNominals<'a>, (), ()>, (), ()>,
    ),
) {
    with_authored_depth(declarations, parameters, 0, bounds, storage, check);
}

pub(super) fn with_authored_depth(
    declarations: &str,
    parameters: &str,
    depth: u32,
    bounds: &Bounds,
    storage: &StorageBudget,
    check: impl for<'a> FnOnce(
        &Program<'a>,
        &KaniMaterial<'_, 'a, CheckedSource<'a, SourceNominals<'a>, (), ()>, (), ()>,
    ),
) {
    let compile_bounds = Bounds::new(limits(1 << 20), Cancel::default());
    let (package, identities) = compiled_function(
        &format!(
            "language \"ix:native\" edition \"1-draft\";\n\
         profile v = \"filament.value.complete/v1\";\n\
         {declarations}\n\
         function keep using v({parameters}): Boolean pure {{ true }}\n"
        ),
        &compile_bounds,
        storage,
    );
    let original = original_function(&package, "keep");
    let scope = ProofBounds::admit(Box::new([]), Box::new([]), depth, None).unwrap();
    let invocation = Invocation::<(), ()>::InputsOnly;
    let bindings = SourceNominalBindings::admit(original, &identities, bounds, storage).unwrap();
    let views = bindings.views().unwrap();
    let declarations = views.declarations();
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
    .unwrap();
    let source = types.member().unwrap();
    let prepared = prepare(&source, bounds, storage).unwrap();
    let material = KaniMaterial::admit(&prepared).unwrap();
    check(material.program(), material.plan());
}

#[trace("FR-060-AC-2", "FR-060-AC-3", "FR-060-AC-4")]
#[test]
fn native_text_keeps_the_original_and_normalized_payloads() {
    let bounds = Bounds::new(limits(64), Cancel::default());
    let storage = StorageBudget::new(StorageClass::Workspace, 1 << 24);
    let text_type = TextType::new(0, 8, TextProfile::Nfc).unwrap();
    let text =
        TextPayload::construct("e\u{301}", Some(r#""e\u{301}""#), &bounds, &storage).unwrap();
    let Outcome::Completed(text) = admit_text(&text, &text_type, &bounds, &storage) else {
        panic!("the owner admits the original and retains its NFC form");
    };
    assert_eq!(text.retained(), "é");
    let text = Value::Text(text);
    with_native_reads(
        "text: Text[0, 8; nfc]",
        &bounds,
        &storage,
        |program, plan| {
            let site = program.read_site_ids()[0];
            let mut words = vec![Word::I64(0); plan.draw_count()];
            plan.observe(program, site, &text, &mut words).unwrap();
            let playback = plan.validate_playback(&words).unwrap();
            let reified = plan.reify_draw(program, site, playback).unwrap();
            let shape = program.site(site).unwrap().shape();
            let original = transport::admit(program, shape, &text, &bounds, &storage).unwrap();
            let rebuilt = transport::admit(program, shape, &reified, &bounds, &storage).unwrap();
            assert!(original
                .same_observation(&rebuilt, &bounds, &storage)
                .unwrap());
        },
    );

    let binary = TextType::new(3, 3, TextProfile::BinaryUtf8).unwrap();
    let currency = TextPayload::construct("€", None, &bounds, &storage).unwrap();
    let Outcome::Completed(currency) = admit_text(&currency, &binary, &bounds, &storage) else {
        panic!("the original binary Text domain measures UTF-8 bytes");
    };
    round_trip_native_value(
        "text: Text[3, 3; binary-utf8]",
        &Value::Text(currency),
        &bounds,
        &storage,
    );
}

#[trace("FR-025-AC-24", "FR-060-AC-3")]
#[test]
fn authored_text_playback_applies_the_original_profile_to_valid_physical_words() {
    let bounds = Bounds::new(limits(16), Cancel::default());
    let storage = StorageBudget::new(StorageClass::Workspace, 1 << 24);
    let decomposed = "e\u{301}";
    for (parameter, profile) in [
        ("text: Text[1, 1; nfc]", TextProfile::Nfc),
        (
            "text: Text[1, 1; unicode-scalars]",
            TextProfile::UnicodeScalars,
        ),
    ] {
        with_native_reads(parameter, &bounds, &storage, |program, plan| {
            let [site] = program.read_site_ids() else {
                panic!("expected one original Text draw");
            };
            let (_, layout) = plan
                .manifest()
                .find(|(representation, _)| representation.site() == *site)
                .expect("the original Text read has a layout");
            let Some(native::NativeLayout::Text {
                raw, is_literal, ..
            }) = &layout.physical.nodes()[0].native
            else {
                panic!("the authored Text read keeps its Text layout");
            };
            let range = layout.draw.clone().expect("the read has a draw span");
            for bytes in ["é".as_bytes(), decomposed.as_bytes(), b"\xff"] {
                let mut words = vec![Word::I64(0); plan.draw_count()];
                words[range.start + *is_literal] = Word::Boolean(false);
                assert_eq!(
                    raw.pack(bytes, &mut words[range.clone()], &bounds).unwrap(),
                    Some(())
                );
                let playback = plan.validate_playback(&words).unwrap();
                let native = plan.reify_draw(program, *site, playback);
                match (bytes, profile) {
                    (b"\xff", _) => assert!(matches!(
                        native,
                        Err(MaterialError::NoncanonicalSite(refused)) if refused == *site
                    )),
                    (bytes, TextProfile::UnicodeScalars) if bytes == decomposed.as_bytes() => {
                        assert!(matches!(
                            native,
                            Err(MaterialError::Proof(ProofRefusal::Stopped(Stop::Semantic(
                                filament_exact::SemanticStop::Refused(
                                    filament_exact::Refusal::TextLengthOutOfDomain { target }
                                )
                            )))) if target == TextType::new(1, 1, profile).unwrap()
                        ));
                    }
                    (bytes, _) => {
                        let Value::Text(text) =
                            native.expect("valid Text under the original profile")
                        else {
                            panic!("replay must reify the authored Text family");
                        };
                        assert_eq!(text.payload().bytes(), bytes);
                        assert_eq!(text.retained(), "é");
                    }
                }
            }
        });
    }
}

#[trace("FR-060-AC-2", "FR-060-AC-3", "FR-060-AC-4")]
#[test]
fn native_json_keeps_canonical_order_and_rejects_unsorted_keys() {
    let bounds = Bounds::new(limits(64), Cancel::default());
    let storage = StorageBudget::new(StorageClass::Workspace, 1 << 24);
    let unsorted = br#"{"a":[{"c":2,"b":1}],"d":null}"#;
    let json = Value::JsonObject(
        JsonObject::from_json_text(std::str::from_utf8(unsorted).unwrap(), &bounds, &storage)
            .unwrap(),
    );
    with_native_reads("doc: JsonObject", &bounds, &storage, |program, plan| {
        let site = program.read_site_ids()[0];
        let mut words = vec![Word::I64(0); plan.draw_count()];
        plan.observe(program, site, &json, &mut words).unwrap();
        let playback = plan.validate_playback(&words).unwrap();
        let reified = plan.reify_draw(program, site, playback).unwrap();
        let shape = program.site(site).unwrap().shape();
        let original = transport::admit(program, shape, &json, &bounds, &storage).unwrap();
        let rebuilt = transport::admit(program, shape, &reified, &bounds, &storage).unwrap();
        assert!(original
            .same_observation(&rebuilt, &bounds, &storage)
            .unwrap());
        for (position, chunk) in unsorted.chunks(8).enumerate() {
            let mut bytes = [0; 8];
            bytes[..chunk.len()].copy_from_slice(chunk);
            words[position + 1] = Word::I64(i64::from_le_bytes(bytes));
        }
        let typed = plan.validate_playback(&words).unwrap();
        assert!(matches!(plan.reify_draw(program, site, typed),
            Err(MaterialError::NoncanonicalSite(refused)) if refused == site));
    });
    let top_level =
        Value::JsonObject(JsonObject::from_json_text("3.0", &bounds, &storage).unwrap());
    round_trip_native_value("doc: JsonObject", &top_level, &bounds, &storage);
}

#[trace("FR-060-AC-1", "FR-060-AC-2", "FR-060-AC-3", "FR-060-AC-4")]
#[test]
fn retained_sequence_slots_distinguish_unavailable_values_and_inactive_padding() {
    let bounds = Bounds::new(limits(1 << 20), Cancel::default());
    let storage = StorageBudget::new(StorageClass::Workspace, 1 << 24);
    let (package, identities) = compiled_function(
        "language \"ix:native\" edition \"1-draft\";\n\
         profile v = \"filament.value.complete/v1\";\n\
         function keep using v(flags: Sequence<Boolean>[0, 3]): Boolean pure { true }\n",
        &bounds,
        &storage,
    );
    let original = original_function(&package, "keep");
    let capacity = Size::Finite(CardinalityBound::new(0, 3).unwrap());
    let scope = ProofBounds::admit(Box::new([]), Box::new([capacity]), 0, None).unwrap();
    let invocation = Invocation::<(), ()>::InputsOnly;
    let declarations = NativeDeclarations(identities);
    let types = SourceReadTypes::project(
        SourceSelection {
            original,
            origin: MemberOrigin::Function(original),
            rule: RuleKind::Function,
            scope: &scope,
            invocation: &invocation,
        },
        &declarations,
        &bounds,
        &storage,
    )
    .unwrap();
    let source = types.member().unwrap();
    let prepared = prepare(&source, &bounds, &storage).unwrap();
    let material = KaniMaterial::admit(&prepared).unwrap();
    let plan = material.plan();
    let program = material.program();
    assert_eq!(program.bound(0).map(|(_, size)| size), Some(capacity));
    assert!(plan.unwind().is_empty(), "the program has no iteration");
    let site = program.read_site_ids()[0];
    let mut words = [
        Word::I64(2),
        Word::Boolean(false),
        Word::Boolean(false),
        Word::Boolean(true),
        Word::Boolean(true),
        Word::Boolean(false),
        Word::Boolean(false),
    ];
    let playback = plan.validate_playback(&words).unwrap();
    let rebuilt = plan.reify_draw(program, site, playback).unwrap();
    let Value::Collection(value) = &rebuilt else {
        panic!("a retained sequence");
    };
    assert!(matches!(
        value.elements(),
        [Value::UnavailableSequenceOccurrence, Value::Boolean(true)]
    ));
    let mut observation = [Word::I64(0); 7];
    plan.observe(program, site, &rebuilt, &mut observation)
        .unwrap();
    assert_eq!(observation, words);
    for position in [2, 5, 6] {
        words[position] = Word::Boolean(true);
        assert!(matches!(
            plan.validate_playback(&words),
            Err(MaterialError::SiteLayout { cause: LayoutError::Padding { position: refused }, .. })
                if position == refused
        ));
        words[position] = Word::Boolean(false);
    }
}

fn round_trip_native_value(
    parameter: &str,
    value: &Value,
    bounds: &Bounds,
    storage: &StorageBudget,
) {
    with_native_reads(parameter, bounds, storage, |program, plan| {
        let site = program.read_site_ids()[0];
        let mut words = vec![Word::I64(0); plan.draw_count()];
        plan.observe(program, site, value, &mut words).unwrap();
        let playback = plan.validate_playback(&words).unwrap();
        let rebuilt = plan.reify_draw(program, site, playback).unwrap();
        let shape = program.site(site).unwrap().shape();
        let original = transport::admit(program, shape, value, bounds, storage).unwrap();
        let rebuilt = transport::admit(program, shape, &rebuilt, bounds, storage).unwrap();
        assert!(original
            .same_observation(&rebuilt, bounds, storage)
            .unwrap());
    });
}

#[trace("FR-060-AC-2", "FR-060-AC-3", "FR-060-AC-4")]
#[test]
fn raw_string_keeps_its_original_utf8() {
    let bounds = Bounds::new(limits(64), Cancel::default());
    let storage = StorageBudget::new(StorageClass::Workspace, 1 << 24);
    let value = Value::string("e\u{301}–raw", &bounds, &storage).unwrap();
    round_trip_native_value("raw: String", &value, &bounds, &storage);
}

#[trace("FR-025-AC-24", "FR-060-AC-6")]
#[test]
fn symbolic_string_admission_matches_native_reification_across_words() {
    let mut value_limits = limits(16);
    value_limits.text_scalars = 3;
    let bounds = Bounds::new(value_limits, Cancel::default());
    let storage = StorageBudget::new(StorageClass::Workspace, 1 << 24);
    with_native_reads("raw: String", &bounds, &storage, |program, plan| {
        let [site] = program.read_site_ids() else {
            panic!("expected one original String draw");
        };
        for (bytes, accepted) in [
            (b"".as_slice(), true),
            (b"\0a", true),
            ("e\u{0301}".as_bytes(), true),
            ("é€𐀀".as_bytes(), true),
            ("\u{d7ff}\u{e000}\u{10ffff}".as_bytes(), true),
            (b"abcd", false),
            (b"\x80", false),
            (b"\xc0\x80", false),
            (b"\xe0\x80\x80", false),
            (b"\xed\xa0\x80", false),
            (b"\xf0\x80\x80\x80", false),
            (b"\xf4\x90\x80\x80", false),
            (b"\xe2a\x80", false),
            (b"\xc3\xa9\xe2\x82\xac\xf0\x90\x80", false),
        ] {
            let mut words = [Word::I64(0); 3];
            words[0] = Word::I64(bytes.len() as i64);
            for (slot, chunk) in words[1..].iter_mut().zip(bytes.chunks(8)) {
                let mut word = [0; 8];
                word[..chunk.len()].copy_from_slice(chunk);
                *slot = Word::I64(i64::from_le_bytes(word));
            }
            let mut symbolic = CgStringUtf8::new();
            for (word_index, word) in words[1..].iter().enumerate() {
                let Word::I64(word) = *word else {
                    unreachable!()
                };
                symbolic.word(
                    word,
                    (bytes.len() as u64).saturating_sub(word_index as u64 * 8),
                );
            }
            assert_eq!(symbolic.admits(3), accepted, "{bytes:?}");
            let playback = plan.validate_playback(&words).unwrap();
            let native = plan.reify_draw(program, *site, playback);
            match native {
                Ok(Value::String(text)) => assert!(accepted && text.as_str().as_bytes() == bytes),
                Err(MaterialError::NoncanonicalSite(refused)) => {
                    assert!(!accepted && refused == *site && std::str::from_utf8(bytes).is_err());
                }
                Err(MaterialError::Proof(ProofRefusal::Stopped(Stop::ValueLimit {
                    limit: filament_exact::LimitKind::TextScalars,
                    bound: 3,
                    ..
                }))) => assert_eq!(bytes, b"abcd"),
                other => panic!("unexpected native String reification of {bytes:?}: {other:?}"),
            }
        }
    });
    assert!(CgStringUtf8::new().admits(0));
}

#[trace("FR-025-AC-24", "FR-060-AC-6")]
#[test]
fn string_admission_uses_only_the_original_active_length_and_words() {
    let mut value_limits = limits(16);
    value_limits.text_scalars = 3;
    let bounds = Bounds::new(value_limits, Cancel::default());
    let storage = StorageBudget::new(StorageClass::Workspace, 1 << 24);
    with_native_reads(
        "raw: String, blob: Bytes, maybe: Option<String>",
        &bounds,
        &storage,
        |program, plan| {
            let mut rust = String::new();
            plan.write_draws(&mut rust).unwrap();
            assert_eq!(rust.matches("kani::any()").count(), plan.draw_count());
            assert_eq!(rust.matches("struct CgStringUtf8").count(), 1);
            assert_eq!(
                rust.matches("kani::assume(cg_string_utf8.admits(3_u64));")
                    .count(),
                2
            );
            for (_, layout) in plan.manifest().filter(|(_, layout)| layout.draw.is_some()) {
                let start = layout.draw.as_ref().unwrap().start;
                for node in layout.physical.nodes() {
                    if let Some(native::NativeLayout::String(words)) = &node.native {
                        let range = words.word_range();
                        let length = start + range.start;
                        let guard = format!("if cg_active_{length} {{\nlet mut cg_string_utf8 = CgStringUtf8::new();");
                        let begin = rust
                            .find(&guard)
                            .expect("original String length gates admission");
                        for (index, word) in range.skip(1).enumerate() {
                            let binding = draw_binding(start + word);
                            let offset = index * 8;
                            let visit = format!("cg_string_utf8.word({binding}, (cg_draw_{length} as u64).saturating_sub({offset}_u64));");
                            let position = rust.find(&visit).unwrap();
                            assert!(position > begin);
                            assert!(
                                rust.find(&format!("let {binding}: i64 = kani::any();"))
                                    .unwrap()
                                    < begin
                            );
                        }
                    }
                }
            }
            let [_, _, maybe] = program.read_site_ids() else {
                panic!("expected three ordered draws")
            };
            let zeros = vec![Word::I64(0); plan.draw_count()];
            let playback = plan.validate_playback(&zeros).unwrap();
            assert!(
                matches!(plan.reify_draw(program, *maybe, playback), Ok(Value::Option(value)) if value.payload().is_none())
            );
        },
    );
}

#[trace("FR-060-AC-2", "FR-060-AC-3", "FR-060-AC-4")]
#[test]
fn raw_bytes_keep_all_octets() {
    let bounds = Bounds::new(limits(64), Cancel::default());
    let storage = StorageBudget::new(StorageClass::Workspace, 1 << 24);
    let value = Value::bytes(&[0x00, 0x80, 0xff], &bounds, &storage).unwrap();
    with_native_reads("blob: Bytes", &bounds, &storage, |program, plan| {
        let site = program.read_site_ids()[0];
        let mut words = vec![Word::I64(0); plan.draw_count()];
        plan.observe(program, site, &value, &mut words).unwrap();
        let playback = plan.validate_playback(&words).unwrap();
        let reified = plan.reify_draw(program, site, playback).unwrap();
        let original = transport::admit(
            program,
            program.site(site).unwrap().shape(),
            &value,
            &bounds,
            &storage,
        )
        .unwrap();
        let rebuilt = transport::admit(
            program,
            program.site(site).unwrap().shape(),
            &reified,
            &bounds,
            &storage,
        )
        .unwrap();
        assert!(original
            .same_observation(&rebuilt, &bounds, &storage)
            .unwrap());

        let byte_word = plan
            .draw_lanes()
            .find_map(|(position, lane)| {
                matches!(
                    lane.domain,
                    crate::core::physical_layout::Domain::PackedBytes { offset: 0, .. }
                )
                .then_some(position)
            })
            .unwrap();
        let mut changed_octet = words.clone();
        if let Word::I64(packed) = changed_octet[byte_word] {
            changed_octet[byte_word] = Word::I64(packed ^ 1);
        }
        let playback = plan.validate_playback(&changed_octet).unwrap();
        let changed = plan.reify_draw(program, site, playback).unwrap();
        let changed = transport::admit(
            program,
            program.site(site).unwrap().shape(),
            &changed,
            &bounds,
            &storage,
        )
        .unwrap();
        assert!(!original
            .same_observation(&changed, &bounds, &storage)
            .unwrap());

        let mut malformed = words;
        malformed[byte_word] = Word::I64(i64::from_le_bytes([0x00, 0x80, 0xff, 0x01, 0, 0, 0, 0]));
        assert!(matches!(plan.validate_playback(&malformed),
            Err(MaterialError::SiteLayout { site: refused, cause: LayoutError::Domain { position } })
                if refused == site && position == byte_word));
    });
}

#[trace("FR-060-AC-2", "FR-060-AC-3", "FR-060-AC-4")]
#[test]
fn authored_integer_range_keeps_full_signed_width() {
    let bounds = Bounds::new(limits(64), Cancel::default());
    let storage = StorageBudget::new(StorageClass::Workspace, 1 << 24);
    with_native_reads(
        &format!("big: Int[{}, {}]", i128::MIN, i128::MAX),
        &bounds,
        &storage,
        |program, plan| {
            let site = program.read_site_ids()[0];
            let (_, layout) = plan.manifest().next().unwrap();
            let offset = layout.physical.nodes()[0].integer_offset().unwrap();
            assert_eq!(offset.minimum(), i128::MIN);
            assert_eq!(offset.maximum_offset(), u128::MAX);
            assert_eq!(offset.words(), 0..2);
            for (value, expected) in [
                (i128::MIN, [Word::I64(0), Word::I64(0)]),
                (-1, [Word::I64(-1), Word::I64(i64::MAX)]),
                (0, [Word::I64(0), Word::I64(i64::MIN)]),
                (i128::MAX, [Word::I64(-1), Word::I64(-1)]),
            ] {
                let mut packed = [Word::I64(0); 2];
                plan.observe(
                    program,
                    site,
                    &Value::Integer(Integer::from(value)),
                    &mut packed,
                )
                .unwrap();
                assert_eq!(packed, expected);
                let playback = plan.validate_playback(&packed).unwrap();
                let rebuilt = plan.reify_draw(program, site, playback).unwrap();
                assert!(
                    matches!(rebuilt, Value::Integer(integer) if integer == Integer::from(value))
                );
            }
        },
    );
}

#[trace("FR-060-AC-2", "FR-060-AC-4")]
#[test]
fn symbolic_integer_offsets_admit_each_code_and_reject_the_first_spare_code() {
    let bounds = Bounds::new(limits(64), Cancel::default());
    let storage = StorageBudget::new(StorageClass::Workspace, 1 << 24);
    with_native_reads(
        &format!("a: Int[-2, 2], b: Int[-7, -7], c: Int[-1, {}]", u64::MAX),
        &bounds,
        &storage,
        |program, plan| {
            let [a, b, c] = program.read_site_ids() else {
                panic!("three original arguments");
            };
            let manifest = plan
                .manifest()
                .map(|(_, layout)| layout)
                .collect::<Vec<_>>();
            assert_eq!(manifest[0].draw, Some(0..1));
            assert_eq!(manifest[1].draw, Some(1..1));
            assert_eq!(manifest[2].draw, Some(1..3));
            let fixed = manifest[1].physical.nodes()[0].integer_offset().unwrap();
            assert_eq!(fixed.minimum(), -7);
            assert_eq!(fixed.maximum_offset(), 0);
            assert!(fixed.words().is_empty());
            plan.observe(program, *b, &Value::Integer(Integer::from(-7_i64)), &mut [])
                .unwrap();

            for code in 0..=4 {
                let words = [Word::I64(code), Word::I64(0), Word::I64(1)];
                let playback = plan.validate_playback(&words).unwrap();
                for (site, expected) in [
                    (*a, i128::from(code) - 2),
                    (*b, -7),
                    (*c, i128::from(u64::MAX)),
                ] {
                    let value = plan.reify_draw(program, site, playback).unwrap();
                    assert!(
                        matches!(value, Value::Integer(rebuilt) if rebuilt == Integer::from(expected))
                    );
                }
                let mut packed = [Word::I64(-1)];
                let value = Value::Integer(Integer::from(code - 2));
                plan.observe(program, *a, &value, &mut packed).unwrap();
                assert_eq!(packed, [Word::I64(code)]);
            }
            for (words, site, position) in [
                ([Word::I64(5), Word::I64(0), Word::I64(1)], *a, 0),
                ([Word::I64(0), Word::I64(1), Word::I64(1)], *c, 1),
            ] {
                assert!(matches!(
                    plan.validate_playback(&words),
                    Err(MaterialError::SiteLayout {
                        site: refused,
                        cause: LayoutError::Domain { position: rejected },
                    }) if refused == site && rejected == position
                ));
            }
            let mut rust = String::new();
            plan.write_draws(&mut rust).unwrap();
            assert_eq!(rust.matches("kani::any()").count(), 3);
            assert!(rust.contains("18446744073709551616_u128"));
        },
    );
}

#[trace("FR-060-AC-2", "FR-060-AC-3", "FR-060-AC-4")]
#[test]
fn decimal_range_retains_source_coefficient_and_scale() {
    let bounds = Bounds::new(limits(64), Cancel::default());
    let storage = StorageBudget::new(StorageClass::Workspace, 1 << 24);
    let spelling = format!("1{}", "0".repeat(80));
    let coefficient = Integer::parse_canonical(
        &spelling,
        &Bounds::new(limits(128), Cancel::default()),
        &storage,
    )
    .unwrap();
    let decimal = Decimal::from_coefficient(coefficient, 80, &bounds, &storage).unwrap();
    let shorter = Decimal::from_coefficient(Integer::one(), 0, &bounds, &storage).unwrap();
    let original = Value::Decimal(decimal);
    let shorter = Value::Decimal(shorter);
    with_native_reads(
        "amount: Decimal[0, 999; 0, 2; exact]",
        &bounds,
        &storage,
        |program, plan| {
            let site = program.read_site_ids()[0];
            let mut words = vec![Word::I64(0); plan.draw_count()];
            plan.observe(program, site, &original, &mut words).unwrap();
            let playback = plan.validate_playback(&words).unwrap();
            let rebuilt = plan.reify_draw(program, site, playback).unwrap();
            let (Value::Decimal(original), Value::Decimal(rebuilt)) = (&original, &rebuilt) else {
                panic!("the original Decimal carrier");
            };
            assert_eq!(
                original.representation().coefficient(),
                rebuilt.representation().coefficient()
            );
            assert_eq!(
                original.representation().scale(),
                rebuilt.representation().scale()
            );
            let mut compact = vec![Word::I64(0); words.len()];
            plan.observe(program, site, &shorter, &mut compact).unwrap();
            assert_ne!(words, compact);
            *words.last_mut().unwrap() = Word::I64(i64::from(u32::MAX) + 1);
            assert!(matches!(
                plan.validate_playback(&words),
                Err(MaterialError::SiteLayout {
                    cause: LayoutError::Domain { .. },
                    ..
                })
            ));
        },
    );
}

pub(in crate::core::proof_material) fn limits(text_input_bytes: u64) -> ValueLimits {
    ValueLimits {
        integer_bits: 4096,
        decimal_digits: 4096,
        scale_expansion: 4096,
        text_input_bytes,
        text_scalars: text_input_bytes,
        normalized_scalars: text_input_bytes,
        unit_edges: 1 << 20,
        value_occurrences: 1 << 20,
    }
}

#[trace("FR-060-AC-2", "FR-060-AC-3", "FR-060-AC-4")]
#[test]
fn carried_quantities_keep_the_original_unit_and_each_exact_carrier() {
    let bounds = Bounds::new(limits(64), Cancel::default());
    let storage = StorageBudget::new(StorageClass::Workspace, 1 << 24);
    with_authored_reads(
        "dimension Length; unit m : Length = rational(1, 1);\n\
         unit cm : Length = rational(1, 100) * m;",
        "i: Quantity<m, Int[-2, 2; nearest-even]>,\n\
         d: Quantity<m, Decimal[-100, 100; 2, 2; exact]>,\n\
         r: Quantity<m, Rational[-3, 7; 1, 12]>,\n\
         cm_value: Quantity<cm, Int[-2, 2]>",
        &bounds,
        &storage,
        |program, plan| {
            let sites = program.read_site_ids();
            let ranges = plan.manifest().filter_map(|(_, site)| site.draw.clone());
            let cases = [(2, 1), (1, 4), (-3, 7), (2, 1)];
            let mut words = vec![Word::I64(0); plan.draw_count()];
            let mut units = Vec::new();
            for ((site, range), (numerator, denominator)) in
                sites.iter().copied().zip(ranges).zip(cases)
            {
                let shape = program.site(site).unwrap().shape();
                let Some(Shape::Scalar(ScalarLaw::Quantity(QuantityDomain::Carrier(original)))) =
                    program.shape(shape)
                else {
                    panic!("each site borrows its checked quantity carrier");
                };
                let magnitude = Rational::from_parts(
                    &Integer::from(numerator as i64),
                    &Integer::from(denominator as i64),
                    &bounds,
                    &storage,
                )
                .unwrap();
                let value = Value::Quantity(Quantity::new(magnitude, original.unit().clone()));
                units.push(original.unit());
                plan.observe(program, site, &value, &mut words[range])
                    .unwrap();
            }
            assert_eq!(
                words,
                [
                    Word::I64(2),
                    Word::I64(25),
                    Word::I64(-3),
                    Word::I64(7),
                    Word::I64(2)
                ]
            );
            assert_eq!(units[0], units[1]);
            assert_eq!(units[0], units[2]);
            assert_ne!(units[0], units[3]);

            let playback = plan.validate_playback(&words).unwrap();
            for ((site, unit), (numerator, denominator)) in
                sites.iter().copied().zip(units.iter()).zip(cases)
            {
                let Value::Quantity(rebuilt) = plan.reify_draw(program, site, playback).unwrap()
                else {
                    panic!("the original quantity site replays its exact value");
                };
                assert_eq!(rebuilt.unit(), *unit);
                assert_eq!(
                    rebuilt.magnitude().numerator(),
                    &Integer::from(numerator as i64)
                );
                assert_eq!(
                    rebuilt.magnitude().denominator(),
                    &Integer::from(denominator as i64)
                );
            }
            let wrong_unit = Value::Quantity(Quantity::new(
                Rational::from_parts(&Integer::from(2_i64), &Integer::one(), &bounds, &storage)
                    .unwrap(),
                units[3].clone(),
            ));
            assert!(
                matches!(plan.observe(program, sites[0], &wrong_unit, &mut words[..1]),
                Err(MaterialError::Transport(TransportError::Domain(shape))) if shape == program.site(sites[0]).unwrap().shape())
            );
        },
    );
}

#[trace("FR-060-AC-2", "FR-060-AC-4")]
#[test]
fn a_closed_quantity_singleton_keeps_its_original_endpoint_and_unit() {
    let bounds = Bounds::new(limits(64), Cancel::default());
    let storage = StorageBudget::new(StorageClass::Workspace, 1 << 24);
    with_authored_reads(
        "dimension Length; unit m : Length = rational(1, 1);",
        "fixed: Quantity<m>[1 m, 1 m]",
        &bounds,
        &storage,
        |program, plan| {
            let site = program.read_site_ids()[0];
            let shape = program.site(site).unwrap().shape();
            let Some(Shape::Scalar(ScalarLaw::Quantity(QuantityDomain::Bounded(domain)))) =
                program.shape(shape)
            else {
                panic!("the original bounded quantity owns both endpoints");
            };
            let words = [Word::I64(0)];
            let playback = plan.validate_playback(&words).unwrap();
            let value = plan.reify_draw(program, site, playback).unwrap();
            let Value::Quantity(quantity) = &value else {
                panic!("a singleton quantity")
            };
            assert_eq!(quantity.unit(), domain.unit());
            assert_eq!(quantity.magnitude(), domain.min().unwrap().magnitude());
            assert_eq!(quantity.magnitude().numerator().to_u64(), Some(1));
            let mut packed = [Word::I64(1)];
            plan.observe(program, site, &value, &mut packed).unwrap();
            assert_eq!(packed, words);
            assert!(
                matches!(plan.validate_playback(&[Word::I64(1)]), Err(MaterialError::SiteLayout {
                site: refused, cause: LayoutError::Domain { position: 0 },
            }) if refused == site)
            );
        },
    );
}

#[test]
#[trace("FR-060-AC-7")]
fn fixed_scale_value_clause_coefficients_are_the_original_two_word_draws() {
    let bounds = Bounds::new(limits(1 << 20), Cancel::default());
    let storage = StorageBudget::new(StorageClass::Workspace, 1 << 24);
    let source = concat!(
        "language \"ix:native\" edition \"1-draft\";\n",
        "profile v = \"filament.value.complete/v1\";\n",
        "type Wide = Decimal[-170141183460469231731687303715884105728,",
        "170141183460469231731687303715884105727;0,0;exact];\n",
        "function keep using v(flag: Boolean, amount: Wide, cents: Decimal[-100,100;2,2;exact], n: Int[-3,3]): Boolean pure { true }\n",
    );
    let (package, _) = compiled_function(source, &bounds, &storage);
    let original = original_function(&package, "keep");
    let material = function_scalar_inputs(original, &bounds, &storage).unwrap();
    let [amount, cents] = material.decimals() else {
        panic!("the two original Decimal arguments")
    };
    assert_eq!(
        (amount.argument, amount.words.clone(), amount.scale),
        (1, 1..3, 0)
    );
    assert_eq!(
        (cents.argument, cents.words.clone(), cents.scale),
        (2, 3..5, 2)
    );
    let lanes = material.slots().lanes();
    assert_eq!(lanes[0].domain, Domain::Boolean);
    assert_eq!(
        lanes[2].domain,
        Domain::SignedHigh {
            low: 1,
            minimum: i128::MIN,
            maximum: i128::MAX
        }
    );
    assert_eq!(
        lanes[4].domain,
        Domain::SignedHigh {
            low: 3,
            minimum: -100,
            maximum: 100
        }
    );
    assert_eq!(
        lanes[5].domain,
        Domain::Signed {
            minimum: -3,
            maximum: 3
        }
    );
    let mut words = [
        Word::Boolean(true),
        Word::I64(0),
        Word::I64(i64::MIN),
        Word::I64(100),
        Word::I64(0),
        Word::I64(-2),
    ];
    material.slots().validate(&words, &bounds).unwrap();
    words[3] = Word::I64(101);
    assert!(matches!(
        material.slots().validate(&words, &bounds),
        Err(LayoutError::Domain { position: 4 })
    ));
}
