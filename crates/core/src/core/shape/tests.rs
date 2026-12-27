// SPDX-License-Identifier: AGPL-3.0-or-later

use filament_exact::{
    Bounds, Cancel, CardinalityBound, CollectionKind, CollectionType, Decimal, DecimalType,
    EnumMember, EnumShape, FloatType, IeeeValue, IeeeWidth, Integer, IntegerInterval, JsonObject,
    MapType, NodeKey, PathSegment, Rational, RationalDomain, RoundingMode, StorageBudget,
    StorageClass, TextProfile, TextType, Uuid, Value, ValueType, VariantId,
};

use fsl_foundation::identity_text::WireLimits;

use super::{
    codec::complete, AdmittedShape, ArmTypes, Composite, Declarations, Member, MemberType, Part,
    Presence, Refusal,
};

fn resources() -> (Bounds, StorageBudget) {
    (
        Bounds::new(
            fsl_foundation::setting::default_value_limits(),
            Cancel::new(),
        ),
        StorageBudget::new(StorageClass::Workspace, 4_000_000),
    )
}

fn interval(lo: i128, hi: i128, bounds: &Bounds, storage: &StorageBudget) -> IntegerInterval {
    IntegerInterval::construct(Integer::from(lo), Integer::from(hi), bounds, storage).unwrap()
}

fn node(name: &str, bounds: &Bounds, storage: &StorageBudget) -> NodeKey {
    NodeKey::construct(
        "test:shape".to_owned(),
        vec![PathSegment::Text(name.to_owned())],
        0,
        bounds,
        storage,
    )
    .unwrap()
}

fn round_trip(ty: &ValueType, value: &Value, bounds: &Bounds, storage: &StorageBudget) {
    let shape = AdmittedShape::derive_intrinsic(ty, bounds, storage).unwrap();
    let words = shape.encode(value, bounds, storage).unwrap();
    let decoded = shape.decode(words.values(), bounds, storage).unwrap();
    let encoded = shape.encode(&decoded, bounds, storage).unwrap();
    assert_eq!(words.values(), encoded.values());
}

#[test]
fn every_intrinsic_scalar_has_a_stable_exact_codec() {
    let (bounds, storage) = resources();
    round_trip(
        &ValueType::Boolean,
        &Value::Boolean(false),
        &bounds,
        &storage,
    );
    round_trip(
        &ValueType::Int(interval(-3, 8, &bounds, &storage)),
        &Value::Integer(Integer::from(-3_i64)),
        &bounds,
        &storage,
    );
    let large = WireLimits::new(&bounds, &storage)
        .parse_integer("12345678901234567890123456789012345678901234567890")
        .unwrap()
        .unwrap();
    round_trip(
        &ValueType::Integer,
        &Value::Integer(large),
        &bounds,
        &storage,
    );

    let rational = RationalDomain::construct(
        interval(-10, 10, &bounds, &storage),
        interval(1, 10, &bounds, &storage),
        &bounds,
        &storage,
    )
    .unwrap();
    let value = Rational::from_parts(
        &Integer::from(-2_i64),
        &Integer::from(3_i64),
        &bounds,
        &storage,
    )
    .unwrap();
    round_trip(
        &ValueType::Rational(rational),
        &Value::Rational(value),
        &bounds,
        &storage,
    );

    let decimal = DecimalType::from_bounds(
        Integer::from(-100_i64),
        Integer::from(100_i64),
        1,
        2,
        RoundingMode::Exact,
        &bounds,
        &storage,
    )
    .unwrap()
    .unwrap();
    let value = Decimal::from_coefficient(Integer::from(15_i64), 2, &bounds, &storage).unwrap();
    round_trip(
        &ValueType::Decimal(decimal),
        &Value::Decimal(value),
        &bounds,
        &storage,
    );

    let ty = ValueType::Float(FloatType::exact(IeeeWidth::Binary32));
    for bits in [0, 0x8000_0000, 0x7f80_0000, 0x7fc0_0001] {
        round_trip(
            &ty,
            &Value::Float(IeeeValue::binary32(bits)),
            &bounds,
            &storage,
        );
    }
    let uuid = Uuid::from_canonical_text("fedcba98-7654-3210-fedc-ba9876543210").unwrap();
    round_trip(&ValueType::Uuid, &Value::Uuid(uuid), &bounds, &storage);
    let timestamp =
        filament_exact::Timestamp::from_canonical_text("-190", &bounds, &storage).unwrap();
    round_trip(
        &ValueType::Timestamp,
        &Value::Timestamp(timestamp),
        &bounds,
        &storage,
    );
}

#[test]
fn wide_integer_keeps_the_original_finite_bounds() {
    let (bounds, storage) = resources();
    let parse = |text| {
        WireLimits::new(&bounds, &storage)
            .parse_integer(text)
            .unwrap()
            .unwrap()
    };
    let upper = "340282366920938463463374607431768211456";
    let ty = ValueType::Int(
        IntegerInterval::construct(Integer::from(-5_i64), parse(upper), &bounds, &storage).unwrap(),
    );
    let shape = AdmittedShape::derive_intrinsic(&ty, &bounds, &storage).unwrap();
    shape.shape().admit_finite(&bounds).unwrap();
    round_trip(&ty, &Value::Integer(parse(upper)), &bounds, &storage);
    let outside = Value::Integer(parse("340282366920938463463374607431768211457"));
    assert!(shape.encode(&outside, &bounds, &storage).is_err());
    let integer_type = ValueType::Integer;
    let integer = AdmittedShape::derive_intrinsic(&integer_type, &bounds, &storage).unwrap();
    let words = integer.encode(&outside, &bounds, &storage).unwrap();
    assert!(shape.decode(words.values(), &bounds, &storage).is_err());
}

#[test]
fn bool_and_integer_reject_out_of_domain_words_and_incomplete_evidence() {
    let (bounds, storage) = resources();
    let ty = ValueType::Int(interval(1, 3, &bounds, &storage));
    let shape = AdmittedShape::derive_intrinsic(&ty, &bounds, &storage).unwrap();
    for words in [&[][..], &[0][..], &[4][..], &[2, 1][..]] {
        assert!(shape.decode(words, &bounds, &storage).is_err(), "{words:?}");
    }
    let boolean = ValueType::Boolean;
    let shape = AdmittedShape::derive_intrinsic(&boolean, &bounds, &storage).unwrap();
    assert!(shape.decode(&[2], &bounds, &storage).is_err());
}

#[test]
fn each_collection_order_keeps_the_exact_membership() {
    let (bounds, storage) = resources();
    for order in CollectionKind::ALL {
        let declared = CollectionType::new(
            order,
            ValueType::Boolean,
            Some(CardinalityBound::at_most(3)),
        );
        let value = complete(filament_exact::form_collection(
            &declared,
            vec![Value::Boolean(true), Value::Boolean(false)],
            &bounds,
            &storage,
        ))
        .unwrap();
        let ty = ValueType::collection(declared, &bounds, &storage).unwrap();
        round_trip(&ty, &value, &bounds, &storage);
        let shape = AdmittedShape::derive_intrinsic(&ty, &bounds, &storage).unwrap();
        assert!(shape
            .contains(&Value::Boolean(true), &value, &bounds, &storage)
            .unwrap());
        if order.is_unique() {
            assert!(shape.decode(&[2, 1, 1], &bounds, &storage).is_err());
        }
    }
}

#[test]
fn option_of_mapping_and_sequence_of_enum_use_the_same_recursive_codec() {
    let (bounds, storage) = resources();
    let variant = VariantId::construct(
        node("Color", &bounds, &storage),
        "Blue".to_owned(),
        &bounds,
        &storage,
    )
    .unwrap();
    let shape = EnumShape::construct(true, vec![variant.clone()], &bounds, &storage).unwrap();
    let seq = CollectionType::new(
        CollectionKind::Sequence,
        ValueType::Enum(shape),
        Some(CardinalityBound::at_most(2)),
    );
    let value = Value::Enum(EnumMember::construct(variant, 0, &bounds, &storage).unwrap());
    let sequence = complete(filament_exact::form_collection(
        &seq,
        vec![value],
        &bounds,
        &storage,
    ))
    .unwrap();
    let map = MapType::new(
        ValueType::Boolean,
        ValueType::collection(seq, &bounds, &storage).unwrap(),
        Some(CardinalityBound::at_most(2)),
    )
    .unwrap();
    let value = filament_exact::from_admitted_map(
        map.checked_copy(&bounds, &storage).unwrap(),
        vec![(Value::Boolean(true), sequence)],
        &bounds,
        &storage,
    )
    .unwrap();
    let map = ValueType::map(map, &bounds, &storage).unwrap();
    let opt = ValueType::option(
        map.checked_copy(&bounds, &storage).unwrap(),
        &bounds,
        &storage,
    )
    .unwrap();
    let value = complete(filament_exact::OptionValue::construct_admitted(
        map,
        Some(value),
        &bounds,
        &storage,
    ))
    .unwrap();
    round_trip(&opt, &value, &bounds, &storage);
}

#[test]
fn text_bytes_and_recursive_json_restore_exact_values() {
    let (bounds, storage) = resources();
    let text = TextType::new(1, 4, TextProfile::Nfc).unwrap();
    let value = complete(filament_exact::text_from_str("é", &text, &bounds, &storage)).unwrap();
    round_trip(
        &ValueType::Text(text),
        &Value::Text(value),
        &bounds,
        &storage,
    );
    round_trip(
        &ValueType::String,
        &Value::string("é𐐀", &bounds, &storage).unwrap(),
        &bounds,
        &storage,
    );
    round_trip(
        &ValueType::Bytes,
        &Value::bytes(&[0, 255], &bounds, &storage).unwrap(),
        &bounds,
        &storage,
    );
    let json =
        JsonObject::from_json_text(r#"{"z":[null,{"a":42}],"a":true}"#, &bounds, &storage).unwrap();
    round_trip(
        &ValueType::JsonObject,
        &Value::JsonObject(json),
        &bounds,
        &storage,
    );
}

#[test]
fn omitted_nested_extent_is_a_located_finite_admission_refusal() {
    let (bounds, storage) = resources();
    let ty = ValueType::option(ValueType::String, &bounds, &storage).unwrap();
    let shape = AdmittedShape::derive_intrinsic(&ty, &bounds, &storage).unwrap();
    let Err(Refusal::RequiresBound { path }) = shape.shape().admit_finite(&bounds) else {
        panic!("the unbounded option payload has no finite representation");
    };
    assert_eq!(path, [Part::Arm(1), Part::Position(0)]);
}

#[test]
fn shared_shape_retains_concrete_declaration_and_presence_through_collections() {
    use filament_exact::{FieldValue, MemberId, MemberOwner, UnionMember, UnionValue};

    struct Nominals<'a> {
        base: &'a NodeKey,
        children: &'a [NodeKey],
        base_fields: &'a [MemberType<'a>],
        child_fields: &'a [MemberType<'a>],
        union: &'a NodeKey,
        cases: &'a [ArmTypes<'a>],
    }

    impl<'a> Declarations<'a> for Nominals<'a> {
        fn composite(&self, declaration: &NodeKey) -> Option<Composite<'a>> {
            if declaration == self.base {
                Some(Composite::Product(self.base_fields))
            } else if declaration == &self.children[0] {
                Some(Composite::Product(self.child_fields))
            } else if declaration == self.union {
                Some(Composite::Sum(self.cases))
            } else {
                None
            }
        }

        fn conforming_products(&self, _: &[Part<'_>], base: &NodeKey) -> &'a [NodeKey] {
            if base == self.base {
                self.children
            } else {
                &[]
            }
        }
    }

    let (bounds, storage) = resources();
    let base = node("Base", &bounds, &storage);
    let children = [node("Child", &bounds, &storage)];
    let union = node("Member", &bounds, &storage);
    let boolean = ValueType::Boolean;
    let key = MemberId::construct(
        MemberOwner::Node(base.clone()),
        "ready".to_owned(),
        &bounds,
        &storage,
    )
    .unwrap();
    let extra = MemberId::construct(
        MemberOwner::Node(children[0].clone()),
        "confirmed".to_owned(),
        &bounds,
        &storage,
    )
    .unwrap();
    let ready = Member::Field {
        key: &key,
        name: "ready",
    };
    let confirmed = Member::Field {
        key: &extra,
        name: "confirmed",
    };
    let base_fields = [MemberType {
        member: ready,
        presence: Presence::Required,
        value_type: &boolean,
    }];
    let child_fields = [
        MemberType {
            member: ready,
            presence: Presence::Required,
            value_type: &boolean,
        },
        MemberType {
            member: confirmed,
            presence: Presence::OptionalNullable,
            value_type: &boolean,
        },
    ];
    let variant =
        VariantId::construct(union.clone(), "Present".to_owned(), &bounds, &storage).unwrap();
    let payload = [ValueType::Composite(base.clone())];
    let cases = [ArmTypes {
        variant: &variant,
        payload: &payload,
    }];
    let declarations = Nominals {
        base: &base,
        children: &children,
        base_fields: &base_fields,
        child_fields: &child_fields,
        union: &union,
        cases: &cases,
    };
    let child = |presence| {
        complete(filament_exact::from_admitted_slots(
            children[0].clone(),
            vec![FieldValue::Present(Value::Boolean(true)), presence].into_boxed_slice(),
            &bounds,
            &storage,
        ))
        .unwrap()
    };

    let set = CollectionType::new(
        CollectionKind::Set,
        ValueType::Composite(base.clone()),
        Some(CardinalityBound::at_most(2)),
    );
    let value = complete(filament_exact::form(
        &set,
        vec![child(FieldValue::Null)],
        &bounds,
        &storage,
    ))
    .unwrap();
    let set_type = ValueType::collection(set, &bounds, &storage).unwrap();
    let set = AdmittedShape::derive(&set_type, &declarations, &bounds, &storage).unwrap();
    let words = set.encode(&value, &bounds, &storage).unwrap();
    assert_eq!(words.values(), [1, 1, 1, 2]);
    let value = set.decode(words.values(), &bounds, &storage).unwrap();
    let Value::Collection(value) = value else {
        panic!("set expected")
    };
    let [Value::Composite(restored)] = value.elements() else {
        panic!("record expected")
    };
    assert_eq!(restored.declaration(), &children[0]);
    assert!(matches!(restored.slots()[1], FieldValue::Null));
    assert!(set.decode(&[1, 2, 1, 2], &bounds, &storage).is_err());

    let union_type = ValueType::Composite(union.clone());
    let shape = AdmittedShape::derive(&union_type, &declarations, &bounds, &storage).unwrap();
    let member =
        UnionMember::construct(union.clone(), "Present".to_owned(), &bounds, &storage).unwrap();
    let value = complete(UnionValue::construct_admitted(
        member,
        vec![child(FieldValue::Absent)],
        &bounds,
        &storage,
    ))
    .unwrap();
    let words = shape.encode(&value, &bounds, &storage).unwrap();
    assert_eq!(words.values(), [0, 1, 1, 1]);
    let decoded = shape.decode(words.values(), &bounds, &storage).unwrap();
    assert_eq!(
        shape.encode(&decoded, &bounds, &storage).unwrap().values(),
        words.values()
    );
}
