// SPDX-License-Identifier: AGPL-3.0-or-later

use filament_exact::{
    admit_text, Decimal, Integer, JsonObject, Outcome, Rational, TextPayload, TextProfile, TextType,
};

use super::*;

#[trace("FR-060-AC-2", "FR-060-AC-3", "FR-060-AC-4")]
#[test]
fn native_text_provenance_and_json_keep_the_original_payload() {
    let compile_bounds = Bounds::new(limits(1 << 20), Cancel::default());
    let bounds = Bounds::new(limits(64), Cancel::default());
    let storage = StorageBudget::new(StorageClass::Workspace, 1 << 24);
    let package = compiled_function(
        "language \"ix:native\" edition \"1-draft\";\n\
         profile v = \"filament.value.complete/v1\";\n\
         function keep using v(text: Text[0, 8; nfc], doc: JsonObject): Boolean pure { true }\n",
        &compile_bounds,
        &storage,
    );
    let original = original_function(&package, "keep");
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
        &bounds,
        &storage,
    )
    .unwrap();
    let source = types.member().unwrap();
    let prepared = prepare(&source, &bounds, &storage).unwrap();
    let material = KaniMaterial::admit(&prepared).unwrap();
    let plan = material.plan();
    let program = material.program();
    let [text_site, json_site, _] = program.read_site_ids() else {
        panic!("two bindings and one condition");
    };
    let text_type = TextType::new(0, 8, TextProfile::Nfc).unwrap();
    let text =
        TextPayload::construct("e\u{301}", Some(r#""e\u{301}""#), &bounds, &storage).unwrap();
    let Outcome::Completed(text) = admit_text(&text, &text_type, &bounds, &storage) else {
        panic!("the owner admits the original and retains its NFC form");
    };
    assert_eq!(text.retained(), "é");
    let text = Value::Text(text);
    let json = Value::JsonObject(
        JsonObject::from_json_text(r#"{"b":2,"a":1}"#, &bounds, &storage).unwrap(),
    );

    let ranges = plan
        .manifest()
        .filter_map(|(_, site)| site.draw.clone())
        .collect::<Vec<_>>();
    let mut words = vec![Word::I64(0); ranges[1].end];
    plan.observe(program, *text_site, &text, &mut words[ranges[0].clone()])
        .unwrap();
    plan.observe(program, *json_site, &json, &mut words[ranges[1].clone()])
        .unwrap();
    let playback = plan.validate_playback(&words).unwrap();
    for (site, original) in [(*text_site, &text), (*json_site, &json)] {
        let reified = plan.reify_draw(program, site, playback).unwrap();
        let shape = program.site(site).unwrap().shape();
        let original = transport::admit(program, shape, original, &bounds, &storage).unwrap();
        let rebuilt = transport::admit(program, shape, &reified, &bounds, &storage).unwrap();
        assert!(original
            .same_observation(&rebuilt, &bounds, &storage)
            .unwrap());
    }

    let noncanonical = br#"{"b":2,"a":1}"#;
    let payload_start = ranges[1].start + 1;
    for (position, chunk) in noncanonical.chunks(8).enumerate() {
        let mut bytes = [0; 8];
        bytes[..chunk.len()].copy_from_slice(chunk);
        words[payload_start + position] = Word::I64(i64::from_le_bytes(bytes));
    }
    let typed = plan.validate_playback(&words).unwrap();
    assert!(matches!(plan.reify_draw(program, *json_site, typed),
        Err(MaterialError::NoncanonicalSite(site)) if site == *json_site));
}

#[trace("FR-060-AC-2", "FR-060-AC-3", "FR-060-AC-4")]
#[test]
fn retained_sequence_slots_distinguish_unavailable_values_and_inactive_padding() {
    let bounds = Bounds::new(limits(1 << 20), Cancel::default());
    let storage = StorageBudget::new(StorageClass::Workspace, 1 << 24);
    let package = compiled_function(
        "language \"ix:native\" edition \"1-draft\";\n\
         profile v = \"filament.value.complete/v1\";\n\
         function keep using v(flags: Sequence<Boolean>[0, 3]): Boolean pure { true }\n",
        &bounds,
        &storage,
    );
    let original = original_function(&package, "keep");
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
        &bounds,
        &storage,
    )
    .unwrap();
    let source = types.member().unwrap();
    let prepared = prepare(&source, &bounds, &storage).unwrap();
    let material = KaniMaterial::admit(&prepared).unwrap();
    let plan = material.plan();
    let program = material.program();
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

#[trace("FR-060-AC-2", "FR-060-AC-3", "FR-060-AC-4")]
#[test]
fn raw_string_octets_and_wide_numbers_keep_native_provenance() {
    let compile_bounds = Bounds::new(limits(1 << 20), Cancel::default());
    let bounds = Bounds::new(limits(64), Cancel::default());
    let storage = StorageBudget::new(StorageClass::Workspace, 1 << 24);
    let package = compiled_function(
        "language \"ix:native\" edition \"1-draft\";\n\
         profile v = \"filament.value.complete/v1\";\n\
         function keep using v(raw: String, blob: Bytes, amount: Decimal[0, 999; 0, 2; exact],
            big: Int[0, 340282366920938463463374607431768211555],
            ratio: Rational[0, 340282366920938463463374607431768211555; 1, 8]): Boolean pure { true }\n",
        &compile_bounds,
        &storage,
    );
    let original = original_function(&package, "keep");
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
        &bounds,
        &storage,
    )
    .unwrap();
    let source = types.member().unwrap();
    let prepared = prepare(&source, &bounds, &storage).unwrap();
    let material = KaniMaterial::admit(&prepared).unwrap();
    let plan = material.plan();
    let program = material.program();
    let sites = program.read_site_ids();
    let spelling = format!("1{}", "0".repeat(80));
    let coefficient = Integer::parse_canonical(&spelling, &compile_bounds, &storage).unwrap();
    let decimal = Decimal::from_coefficient(coefficient, 80, &bounds, &storage).unwrap();
    let shorter = Decimal::from_coefficient(Integer::one(), 0, &bounds, &storage).unwrap();
    let numerator =
        Integer::parse_canonical("340282366920938463463374607431768211555", &bounds, &storage)
            .unwrap();
    let ratio = Rational::from_parts(&numerator, &Integer::from(7_i64), &bounds, &storage).unwrap();
    let values = [
        Value::string("e\u{301}–raw", &bounds, &storage).unwrap(),
        Value::bytes(&[0x00, 0x80, 0xff], &bounds, &storage).unwrap(),
        Value::Decimal(decimal),
        Value::Integer(numerator),
        Value::Rational(ratio),
    ];
    let ranges = plan
        .manifest()
        .filter_map(|(_, layout)| layout.draw.clone())
        .collect::<Vec<_>>();
    assert_eq!(ranges.len(), values.len());
    let mut words = vec![Word::I64(0); plan.draw_count()];
    for ((site, range), original) in sites.iter().zip(&ranges).zip(&values) {
        plan.observe(program, *site, original, &mut words[range.clone()])
            .unwrap();
    }
    let playback = plan.validate_playback(&words).unwrap();
    for (site, original) in sites.iter().zip(&values) {
        let rebuilt = plan.reify_draw(program, *site, playback).unwrap();
        let shape = program.site(*site).unwrap().shape();
        let original = transport::admit(program, shape, original, &bounds, &storage).unwrap();
        let rebuilt = transport::admit(program, shape, &rebuilt, &bounds, &storage).unwrap();
        assert!(original
            .same_observation(&rebuilt, &bounds, &storage)
            .unwrap());
    }
    let shorter = Value::Decimal(shorter);
    let range = ranges[2].clone();
    let mut compact = vec![Word::I64(0); range.len()];
    plan.observe(program, sites[2], &shorter, &mut compact)
        .unwrap();
    assert_ne!(words[range.clone()], compact);
    words[range.end - 1] = Word::I64(i64::from(u32::MAX) + 1);
    assert!(matches!(
        plan.validate_playback(&words),
        Err(MaterialError::SiteLayout {
            cause: LayoutError::Domain { .. },
            ..
        })
    ));
}

fn limits(text_input_bytes: u64) -> ValueLimits {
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
