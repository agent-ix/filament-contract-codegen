// SPDX-License-Identifier: AGPL-3.0-or-later

use filament_exact::{
    Bounds, Cancel, CardinalityBound, CollectionKind, CollectionType, Decimal, DecimalType,
    EnumMember, EnumShape, FloatType, IeeeValue, IeeeWidth, Integer, IntegerInterval, JsonObject,
    MapType, NodeKey, PathSegment, Rational, RationalDomain, RoundingMode, StorageBudget,
    StorageClass, TextProfile, TextType, Uuid, Value, ValueType, VariantId,
};

use fsl_foundation::identity_text::WireLimits;
use ix_trace_rs::trace;

use super::{
    codec::complete, AdmittedShape, ArmTypes, Composite, Declarations, JsonArm, Member, MemberType,
    Part, Presence, Refusal, Sequence, Shape, Sum,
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
#[trace("FR-022-AC-46")]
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
    let ty = ValueType::Float(FloatType::exact(IeeeWidth::Binary64));
    for bits in [
        1,
        0x8000_0000_0000_0000,
        0xfff0_0000_0000_0000,
        0x7ff8_0000_0000_0001,
    ] {
        round_trip(
            &ty,
            &Value::Float(IeeeValue::binary64(bits)),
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
#[trace("FR-022-AC-46")]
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
    shape.admit_finite(&bounds, &storage).unwrap();
    round_trip(&ty, &Value::Integer(parse(upper)), &bounds, &storage);
    let outside = Value::Integer(parse("340282366920938463463374607431768211457"));
    assert!(shape.encode(&outside, &bounds, &storage).is_err());
    let integer_type = ValueType::Integer;
    let integer = AdmittedShape::derive_intrinsic(&integer_type, &bounds, &storage).unwrap();
    let words = integer.encode(&outside, &bounds, &storage).unwrap();
    assert!(shape.decode(words.values(), &bounds, &storage).is_err());
}

#[test]
#[trace("FR-022-AC-46")]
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
#[trace("FR-022-AC-46")]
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
#[trace("FR-022-AC-46")]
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
#[trace("FR-022-AC-46")]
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
#[trace("FR-022-AC-46")]
fn omitted_nested_extent_is_a_located_finite_admission_refusal() {
    let (bounds, storage) = resources();
    let ty = ValueType::option(ValueType::String, &bounds, &storage).unwrap();
    let shape = AdmittedShape::derive_intrinsic(&ty, &bounds, &storage).unwrap();
    let Err(Refusal::RequiresBound { path }) = shape.admit_finite(&bounds, &storage) else {
        panic!("the unbounded option payload has no finite representation");
    };
    assert_eq!(path, [Part::Arm(1), Part::Position(0)]);
}

#[test]
#[trace("FR-022-AC-46")]
fn deep_shape_round_trips_and_checks_the_original_bounds() {
    const LEVELS: usize = 320;
    let (bounds, _) = resources();
    let storage = StorageBudget::new(StorageClass::Workspace, 128_000_000);
    let mut ty = ValueType::Boolean;
    let mut value = Value::Boolean(true);
    for _ in 0..LEVELS {
        let payload = ty.checked_copy(&bounds, &storage).unwrap();
        value = complete(filament_exact::OptionValue::construct_admitted(
            payload,
            Some(value),
            &bounds,
            &storage,
        ))
        .unwrap();
        ty = ValueType::option(ty, &bounds, &storage).unwrap();
    }
    let shape = AdmittedShape::derive_intrinsic(&ty, &bounds, &storage).unwrap();
    let mut deepest = 0;
    shape
        .visit(&bounds, &storage, &mut |path, _| {
            deepest = deepest.max(path.len());
            Ok(())
        })
        .unwrap();
    assert_eq!(deepest, 2 * LEVELS);
    shape.admit_finite(&bounds, &storage).unwrap();
    round_trip(&ty, &value, &bounds, &storage);

    let mut limits = *bounds.limits();
    limits.value_occurrences = 128;
    let bounded = Bounds::new(limits, Cancel::new());
    assert!(matches!(
        AdmittedShape::derive_intrinsic(&ty, &bounded, &storage),
        Err(Refusal::Stopped(filament_exact::Stop::ValueLimit {
            limit: filament_exact::LimitKind::ValueOccurrences,
            ..
        }))
    ));
}

#[test]
#[trace("FR-022-AC-46", "TC-985")]
fn recursive_optional_field_keeps_one_nominal_shape_and_round_trips() {
    use filament_exact::FieldValue;
    use filament_semantic_value::declaration::{
        CompositeDeclaration, CompositeShape, FieldDeclaration, TypeEnvironment,
        TypeEnvironmentLimits,
    };

    let (bounds, storage) = resources();
    let declaration = node("Node", &bounds, &storage);
    let ty = ValueType::Composite(declaration.clone());
    let record = CompositeDeclaration::new(
        declaration.clone(),
        "Node",
        CompositeShape::Record(vec![FieldDeclaration::new(
            "next",
            ty.checked_copy(&bounds, &storage).unwrap(),
            filament_exact::Presence::Optional,
        )]),
    );
    let types = TypeEnvironment::bounded(
        [record],
        [],
        TypeEnvironmentLimits::default(),
        &bounds,
        &storage,
    )
    .unwrap();
    let declarations = super::CheckedDeclarations::new(&types, &bounds, &storage);
    let shape = AdmittedShape::derive(&ty, &declarations, &bounds, &storage).unwrap();
    let Shape::Product { fields, .. } = shape.shape() else {
        panic!("the original Node is a product");
    };
    assert!(std::ptr::eq(
        shape.at(fields[0].shape).unwrap(),
        shape.shape()
    ));
    assert!(matches!(
        shape.admit_finite(&bounds, &storage),
        Err(Refusal::RequiresBound { path }) if path == [Part::Field("next")]
    ));
    let wrap = |field| {
        complete(filament_exact::from_admitted_slots(
            declaration.clone(),
            Box::new([field]),
            &bounds,
            &storage,
        ))
        .unwrap()
    };
    let mut value = wrap(FieldValue::Absent);
    for _ in 0..6 {
        value = wrap(FieldValue::Present(value));
    }
    let words = shape.encode(&value, &bounds, &storage).unwrap();
    assert_eq!(words.values(), [0, 0, 0, 0, 0, 0, 1]);
    let decoded = shape.decode(words.values(), &bounds, &storage).unwrap();
    assert_eq!(
        shape.encode(&decoded, &bounds, &storage).unwrap().values(),
        words.values()
    );
    assert!(shape.decode(&[0, 0, 0], &bounds, &storage).is_err());
}

#[test]
#[trace("FR-022-AC-46", "TC-817")]
fn recursive_sum_uses_its_checked_escape_arm_in_the_same_codec() {
    use filament_exact::{UnionMember, UnionValue};

    struct Union<'a> {
        key: &'a NodeKey,
        arms: &'a [ArmTypes<'a>],
    }

    impl<'a> Declarations<'a> for Union<'a> {
        fn composite(&self, declaration: &NodeKey) -> Result<Option<Composite<'a>>, Refusal<'a>> {
            Ok((declaration == self.key).then_some(Composite::Sum(self.arms)))
        }
    }

    let (bounds, storage) = resources();
    let key = node("List", &bounds, &storage);
    let end = UnionMember::construct(key.clone(), "End".to_owned(), &bounds, &storage).unwrap();
    let next = UnionMember::construct(key.clone(), "Next".to_owned(), &bounds, &storage).unwrap();
    let payload = [ValueType::Composite(key.clone())];
    let arms = [
        ArmTypes {
            variant: end.variant(),
            payload: &[],
        },
        ArmTypes {
            variant: next.variant(),
            payload: &payload,
        },
    ];
    let declarations = Union {
        key: &key,
        arms: &arms,
    };
    let shape = AdmittedShape::derive(&payload[0], &declarations, &bounds, &storage).unwrap();
    let value = complete(UnionValue::construct_admitted(
        end.clone(),
        Vec::new(),
        &bounds,
        &storage,
    ))
    .unwrap();
    let value = complete(UnionValue::construct_admitted(
        next.clone(),
        vec![value],
        &bounds,
        &storage,
    ))
    .unwrap();
    let words = shape.encode(&value, &bounds, &storage).unwrap();
    assert_eq!(words.values(), [1, 0]);
    let decoded = shape.decode(words.values(), &bounds, &storage).unwrap();
    assert_eq!(
        shape.encode(&decoded, &bounds, &storage).unwrap().values(),
        words.values()
    );
    assert!(matches!(
        shape.admit_finite(&bounds, &storage),
        Err(Refusal::RequiresBound { path }) if path == [Part::Arm(1), Part::Position(0)]
    ));
}

#[test]
#[trace("FR-022-AC-46")]
fn deep_shape_json_preserves_the_exact_reader_boundary() {
    use filament_exact::{JsonObjectError, SemanticStop, Stop};

    let (bounds, storage) = resources();
    let nested = |levels| format!("{}true{}", "[".repeat(levels), "]".repeat(levels));
    let source = nested(127);
    let value = Value::JsonObject(JsonObject::from_json_text(&source, &bounds, &storage).unwrap());
    round_trip(&ValueType::JsonObject, &value, &bounds, &storage);

    let ty = ValueType::JsonObject;
    let shape = AdmittedShape::derive_intrinsic(&ty, &bounds, &storage).unwrap();
    let Shape::Sum {
        kind: Sum::Json(_),
        arms,
    } = shape.shape()
    else {
        panic!("expected JSON alternatives");
    };
    let array = arms[JsonArm::Array.rank()].payload[0];
    let Some(Shape::Seq {
        elem,
        kind: Sequence::JsonArray,
        ..
    }) = shape.at(array)
    else {
        panic!("expected a recursive array");
    };
    assert!(std::ptr::eq(shape.at(*elem).unwrap(), shape.shape()));
    let object = arms[JsonArm::Object.rank()].payload[0];
    let Some(Shape::Map {
        key,
        value,
        declared: None,
        ..
    }) = shape.at(object)
    else {
        panic!("expected a recursive object");
    };
    assert!(matches!(
        shape.at(*key),
        Some(Shape::Seq {
            kind: Sequence::String,
            ..
        })
    ));
    assert!(std::ptr::eq(shape.at(*value).unwrap(), shape.shape()));
    let mut visits = 0;
    shape
        .visit(&bounds, &storage, &mut |_, _| {
            visits += 1;
            Ok(())
        })
        .unwrap();
    assert_eq!(visits, 8);

    for depth in [128, 320] {
        assert!(matches!(
            JsonObject::from_json_text(&nested(depth), &bounds, &storage),
            Err(Stop::Semantic(SemanticStop::JsonObject(
                JsonObjectError::InvalidJson
            )))
        ));
        let mut words = [JsonArm::Array.rank() as i128, 1].repeat(depth);
        words.push(JsonArm::True.rank() as i128);
        assert!(matches!(
            shape.decode(&words, &bounds, &storage),
            Err(Refusal::Stopped(Stop::Semantic(SemanticStop::JsonObject(
                JsonObjectError::InvalidJson
            ))))
        ));
    }
}

#[test]
#[trace("FR-022-AC-46")]
fn reference_and_clock_transport_keep_complete_admitted_identities() {
    use std::sync::Arc;

    use filament_exact::{
        ClockPlaceReference, EffectiveId, ObjectId, ObjectReference, OriginalDeclarationKey,
        PopulationId, UniverseId,
    };

    struct Identities<'a> {
        population: &'a PopulationId,
        references: &'a [ObjectReference],
        clocks: Arc<Vec<ClockPlaceReference>>,
    }

    impl<'a> Declarations<'a> for Identities<'a> {
        fn composite(&self, _: &NodeKey) -> Result<Option<Composite<'a>>, Refusal<'a>> {
            Ok(None)
        }

        fn reference(
            &self,
            _: &[Part<'_>],
            _: &EffectiveId,
        ) -> Option<(&'a PopulationId, u64, &'a [ObjectReference])> {
            Some((self.population, 2, self.references))
        }

        fn clock_references(&self, _: &[Part<'_>]) -> Option<Arc<Vec<ClockPlaceReference>>> {
            Some(Arc::clone(&self.clocks))
        }
    }

    let (bounds, storage) = resources();
    let universe =
        |name| UniverseId::construct(node(name, &bounds, &storage), &bounds, &storage).unwrap();
    let declared = |name: &str| {
        OriginalDeclarationKey::construct("types".to_owned(), name.to_owned(), &bounds, &storage)
            .unwrap()
    };
    let base = EffectiveId::construct(None, declared("Base"), &bounds, &storage).unwrap();
    let child = EffectiveId::construct(None, declared("Child"), &bounds, &storage).unwrap();
    let object = ObjectId::construct("absent".to_owned(), &bounds, &storage).unwrap();
    let reference = |universe, object_type| {
        ObjectReference::construct(universe, object_type, object.clone(), &bounds, &storage)
            .unwrap()
    };
    let references = [reference(universe("Root"), child.clone())];
    let population =
        PopulationId::construct(node("Population", &bounds, &storage), &bounds, &storage).unwrap();

    // Canonical clock-place spelling from the checked clock-place vocabulary.
    let components = [
        r#"["source","a","i","ix://i/calls"]"#,
        r#""c/d""#,
        r#"["source","a","i","ix://i/C"]"#,
        r#"[["field",["source","a","i","ix://i/C"],"ix://i/C/x",["clock"]]]"#,
        "[]",
    ];
    let place = format!(
        "place/v2/{}",
        components
            .map(|component| {
                component
                    .bytes()
                    .map(|byte| format!("{byte:02x}"))
                    .collect::<String>()
            })
            .join("/")
    );
    let clock = |universe| ClockPlaceReference::new(universe, &place, &bounds, &storage).unwrap();
    let clocks = Arc::new(vec![clock(universe("Root"))]);
    let authority = Identities {
        population: &population,
        references: &references,
        clocks: Arc::clone(&clocks),
    };

    let reference_type = ValueType::Reference(base.clone());
    let shape = AdmittedShape::derive(&reference_type, &authority, &bounds, &storage).unwrap();
    let value = Value::Reference(reference(universe("Root"), child.clone()));
    let encoded = shape.encode(&value, &bounds, &storage).unwrap();
    let Value::Reference(decoded) = shape.decode(encoded.values(), &bounds, &storage).unwrap()
    else {
        panic!("reference expected")
    };
    assert_eq!(decoded.object_type(), &child);
    assert_eq!(decoded.object().as_str(), "absent");
    assert!(shape
        .encode(
            &Value::Reference(reference(universe("Root"), base)),
            &bounds,
            &storage
        )
        .is_err());
    assert!(shape
        .encode(
            &Value::Reference(reference(universe("Other"), child)),
            &bounds,
            &storage
        )
        .is_err());

    let clock_type = ValueType::ClockReference;
    let shape = AdmittedShape::derive(&clock_type, &authority, &bounds, &storage).unwrap();
    let super::Shape::Scalar(super::Scalar::ClockReference(held)) = shape.shape() else {
        panic!("the shared Shape must retain the existing clock-place domain");
    };
    assert!(Arc::ptr_eq(&clocks, held));
    let original = clocks[0].checked_copy(&bounds, &storage).unwrap();
    let encoded = shape
        .encode(&Value::ClockReference(original), &bounds, &storage)
        .unwrap();
    let Value::ClockReference(decoded) = shape.decode(encoded.values(), &bounds, &storage).unwrap()
    else {
        panic!("clock reference expected")
    };
    assert_eq!(decoded.universe(), &universe("Root"));
    assert_eq!(decoded.text(), place);
    assert!(shape
        .encode(
            &Value::ClockReference(clock(universe("Other"))),
            &bounds,
            &storage
        )
        .is_err());
}

#[test]
#[trace("FR-022-AC-46")]
fn float_key_identity_and_ieee_comparison_keep_distinct_laws() {
    let (bounds, storage) = resources();
    let float = FloatType::exact(IeeeWidth::Binary32);
    let present = || Value::Float(IeeeValue::binary32(0));
    let absent = || Value::Float(IeeeValue::binary32(0x8000_0000));
    let float_type = ValueType::Float(float);
    let scalar = AdmittedShape::derive_intrinsic(&float_type, &bounds, &storage).unwrap();
    assert!(scalar
        .equal(&present(), &absent(), &bounds, &storage)
        .unwrap());
    assert!(!scalar
        .ieee_relation(
            filament_exact::IeeeComparison::BitIdentical,
            &present(),
            &absent(),
            &bounds,
            &storage
        )
        .unwrap());

    let map = MapType::new(
        ValueType::Float(float),
        ValueType::Boolean,
        Some(CardinalityBound::at_most(1)),
    )
    .unwrap();
    let value = filament_exact::from_admitted_map(
        map.checked_copy(&bounds, &storage).unwrap(),
        vec![(present(), Value::Boolean(true))],
        &bounds,
        &storage,
    )
    .unwrap();
    let map_type = ValueType::map(map, &bounds, &storage).unwrap();
    let shape = AdmittedShape::derive_intrinsic(&map_type, &bounds, &storage).unwrap();
    assert!(shape
        .contains(&present(), &value, &bounds, &storage)
        .unwrap());
    assert!(!shape
        .contains(&absent(), &value, &bounds, &storage)
        .unwrap());
}

#[test]
#[trace("FR-022-AC-46")]
fn quantity_shape_keeps_exact_unit_carrier_and_magnitude_limits() {
    use filament_exact::{
        BoundedQuantityType, CarriedQuantityType, Quantity, QuantityCarrier, UnitId,
    };

    let (bounds, storage) = resources();
    let unit = UnitId::Declared(node("unit", &bounds, &storage));
    let quantity = |n: i64, d: i64| {
        Quantity::new(
            Rational::from_parts(&Integer::from(n), &Integer::from(d), &bounds, &storage).unwrap(),
            unit.clone(),
        )
    };
    let quarter = Value::Quantity(quantity(1, 4));
    let plain = ValueType::Quantity(unit.clone());
    round_trip(&plain, &quarter, &bounds, &storage);
    let plain = AdmittedShape::derive_intrinsic(&plain, &bounds, &storage).unwrap();
    assert!(matches!(
        plain.admit_finite(&bounds, &storage),
        Err(Refusal::RequiresBound { .. })
    ));

    let bounded = ValueType::BoundedQuantity(
        BoundedQuantityType::construct(
            unit.clone(),
            Some(quantity(0, 1)),
            Some(quantity(1, 2)),
            &bounds,
            &storage,
        )
        .unwrap(),
    );
    round_trip(&bounded, &quarter, &bounds, &storage);
    let bounded = AdmittedShape::derive_intrinsic(&bounded, &bounds, &storage).unwrap();
    assert!(bounded
        .encode(&Value::Quantity(quantity(3, 4)), &bounds, &storage)
        .is_err());

    let decimal = DecimalType::from_bounds(
        Integer::from(-100_i64),
        Integer::from(100_i64),
        0,
        2,
        RoundingMode::Exact,
        &bounds,
        &storage,
    )
    .unwrap()
    .unwrap();
    let carried = ValueType::CarriedQuantity(CarriedQuantityType::new(
        unit.clone(),
        QuantityCarrier::Decimal(decimal),
    ));
    round_trip(&carried, &quarter, &bounds, &storage);
    let carried = AdmittedShape::derive_intrinsic(&carried, &bounds, &storage).unwrap();
    carried.admit_finite(&bounds, &storage).unwrap();
    assert!(carried
        .encode(&Value::Quantity(quantity(1, 3)), &bounds, &storage)
        .is_err());
}

#[test]
#[trace("FR-022-AC-46")]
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
        fn composite(&self, declaration: &NodeKey) -> Result<Option<Composite<'a>>, Refusal<'a>> {
            Ok(if declaration == self.base {
                Some(Composite::Product(self.base_fields))
            } else if declaration == &self.children[0] {
                Some(Composite::Product(self.child_fields))
            } else if declaration == self.union {
                Some(Composite::Sum(self.cases))
            } else {
                None
            })
        }

        fn conforming_products(
            &self,
            base: &NodeKey,
            visit: &mut dyn FnMut(&'a NodeKey) -> Result<(), Refusal<'a>>,
        ) -> Result<(), Refusal<'a>> {
            if base == self.base {
                for child in self.children {
                    visit(child)?;
                }
            }
            Ok(())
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

#[test]
#[trace("FR-022-AC-46")]
fn tuple_uses_the_checked_positions_and_rejects_a_swapped_value() {
    use filament_exact::FieldValue;
    use filament_semantic_value::declaration::{
        CompositeDeclaration, CompositeShape, TypeEnvironment, TypeEnvironmentLimits,
    };

    let (bounds, storage) = resources();
    let key = node("Tuple", &bounds, &storage);
    let integer = ValueType::Int(interval(5, 9, &bounds, &storage));
    let declaration = CompositeDeclaration::new(
        key.clone(),
        "Tuple",
        CompositeShape::Tuple(vec![ValueType::Boolean, integer]),
    );
    let types = TypeEnvironment::bounded(
        [declaration],
        [],
        TypeEnvironmentLimits::default(),
        &bounds,
        &storage,
    )
    .unwrap();
    let authority = super::CheckedDeclarations::new(&types, &bounds, &storage);
    let ty = ValueType::Composite(key.clone());
    let shape = AdmittedShape::derive(&ty, &authority, &bounds, &storage).unwrap();
    let tuple = |values: [Value; 2]| {
        complete(filament_exact::from_admitted_slots(
            key.clone(),
            Box::new(values.map(FieldValue::Present)),
            &bounds,
            &storage,
        ))
        .unwrap()
    };
    let value = tuple([Value::Boolean(true), Value::Integer(Integer::from(7_i64))]);
    let words = shape.encode(&value, &bounds, &storage).unwrap();
    assert_eq!(words.values(), [1, 7]);
    let decoded = shape.decode(words.values(), &bounds, &storage).unwrap();
    let Value::Composite(decoded) = decoded else {
        panic!("the tuple retains its exact declaration");
    };
    assert_eq!(decoded.declaration(), &key);
    assert_eq!(decoded.slots().len(), 2);
    assert!(shape.decode(&[7, 1], &bounds, &storage).is_err());
    let swapped = tuple([Value::Integer(Integer::from(7_i64)), Value::Boolean(true)]);
    assert!(shape.encode(&swapped, &bounds, &storage).is_err());
}

#[test]
#[trace("FR-022-AC-46", "FR-106-AC-80")]
fn population_handle_and_nested_reference_keep_their_checked_identity() {
    use filament_exact::{
        EffectiveId, FieldValue, MemberId, MemberOwner, ObjectId, ObjectReference,
        OriginalDeclarationKey, PopulationId, UniverseId,
    };

    struct Slots<'a> {
        record: &'a NodeKey,
        fields: &'a [MemberType<'a>],
        population: &'a PopulationId,
        element: &'a ValueType,
        object_type: &'a EffectiveId,
        references: &'a [ObjectReference],
    }

    impl<'a> Declarations<'a> for Slots<'a> {
        fn composite(&self, declaration: &NodeKey) -> Result<Option<Composite<'a>>, Refusal<'a>> {
            Ok((declaration == self.record).then_some(Composite::Product(self.fields)))
        }

        fn reference(
            &self,
            _: &[Part<'_>],
            object: &EffectiveId,
        ) -> Option<(&'a PopulationId, u64, &'a [ObjectReference])> {
            (object == self.object_type).then_some((self.population, 3, self.references))
        }

        fn population(&self, _: &[Part<'_>]) -> Option<(&'a PopulationId, &'a ValueType, u64)> {
            Some((self.population, self.element, 3))
        }
    }

    let (bounds, storage) = resources();
    let record = node("Record", &bounds, &storage);
    let population =
        PopulationId::construct(node("Population", &bounds, &storage), &bounds, &storage).unwrap();
    let foreign =
        PopulationId::construct(node("Foreign", &bounds, &storage), &bounds, &storage).unwrap();
    let declaration = OriginalDeclarationKey::construct(
        "types".to_owned(),
        "Object".to_owned(),
        &bounds,
        &storage,
    )
    .unwrap();
    let object_type = EffectiveId::construct(None, declaration, &bounds, &storage).unwrap();
    let universe =
        UniverseId::construct(node("Universe", &bounds, &storage), &bounds, &storage).unwrap();
    let reference = ObjectReference::construct(
        universe,
        object_type.clone(),
        ObjectId::construct("absent".to_owned(), &bounds, &storage).unwrap(),
        &bounds,
        &storage,
    )
    .unwrap();
    let references = [reference];
    let member = MemberId::construct(
        MemberOwner::Node(record.clone()),
        "target".to_owned(),
        &bounds,
        &storage,
    )
    .unwrap();
    let reference_type = ValueType::Reference(object_type.clone());
    let fields = [MemberType {
        member: Member::Field {
            key: &member,
            name: "target",
        },
        presence: Presence::Required,
        value_type: &reference_type,
    }];
    let record_type = ValueType::Composite(record.clone());
    let authority = Slots {
        record: &record,
        fields: &fields,
        population: &population,
        element: &record_type,
        object_type: &object_type,
        references: &references,
    };
    let population_type = ValueType::Population(Some(2));
    let shape = AdmittedShape::derive(&population_type, &authority, &bounds, &storage).unwrap();
    let Shape::Seq {
        elem,
        len,
        kind: Sequence::Population(id),
        ..
    } = shape.shape()
    else {
        panic!("the population retains its member representation");
    };
    assert_eq!(*id, &population);
    assert_eq!(*len, super::Extent::Bounded(CardinalityBound::at_most(2)));
    assert!(matches!(shape.at(*elem), Some(Shape::Product { .. })));
    let words = shape
        .encode(&Value::Population(population.clone()), &bounds, &storage)
        .unwrap();
    assert_eq!(words.values(), [0]);
    assert!(
        matches!(shape.decode(words.values(), &bounds, &storage).unwrap(), Value::Population(id) if id == population)
    );
    assert!(shape
        .encode(&Value::Population(foreign), &bounds, &storage)
        .is_err());

    let optional_record = ValueType::option(
        record_type.checked_copy(&bounds, &storage).unwrap(),
        &bounds,
        &storage,
    )
    .unwrap();
    let map = MapType::new(
        ValueType::Boolean,
        optional_record,
        Some(CardinalityBound::at_most(1)),
    )
    .unwrap();
    let value = complete(filament_exact::from_admitted_slots(
        record.clone(),
        Box::new([FieldValue::Present(Value::Reference(references[0].clone()))]),
        &bounds,
        &storage,
    ))
    .unwrap();
    let value = complete(filament_exact::OptionValue::construct_admitted(
        record_type.checked_copy(&bounds, &storage).unwrap(),
        Some(value),
        &bounds,
        &storage,
    ))
    .unwrap();
    let value = filament_exact::from_admitted_map(
        map.checked_copy(&bounds, &storage).unwrap(),
        vec![(Value::Boolean(true), value)],
        &bounds,
        &storage,
    )
    .unwrap();
    let ty = ValueType::map(map, &bounds, &storage).unwrap();
    let shape = AdmittedShape::derive(&ty, &authority, &bounds, &storage).unwrap();
    let words = shape.encode(&value, &bounds, &storage).unwrap();
    let decoded = shape.decode(words.values(), &bounds, &storage).unwrap();
    assert_eq!(
        shape.encode(&decoded, &bounds, &storage).unwrap().values(),
        words.values()
    );
    let mut wrong_slot = words.values().to_vec();
    *wrong_slot.last_mut().unwrap() = 1;
    assert!(shape.decode(&wrong_slot, &bounds, &storage).is_err());
}
