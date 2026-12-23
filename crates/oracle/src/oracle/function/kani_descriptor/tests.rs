use super::*;
use filament_exact::{
    BoundedQuantityType, CardinalityBound, CarriedQuantityType, CollectionKind, CollectionType,
    DecimalType, EffectiveId, EnumShape, FloatType, IeeeWidth, Integer, IntegerInterval, MapType,
    NodeKey, OriginalDeclarationKey, PathSegment, Quantity, QuantityCarrier, Rational,
    RationalDomain, RoundingMode, TextProfile, TextType, UnitId, ValueType, VariantId,
};
use ix_trace_rs::trace;
use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::path::Path;
use std::process::Command;

fn int(text: &str) -> Integer {
    let (bounds, storage) = owners();
    Integer::parse_canonical(text, &bounds, &storage).expect("canonical fixture integer")
}

fn interval(lower: &str, upper: &str) -> IntegerInterval {
    let (bounds, storage) = owners();
    IntegerInterval::construct(int(lower), int(upper), &bounds, &storage)
        .expect("ordered bounded interval")
}

fn key(ordinal: u64) -> NodeKey {
    let (bounds, storage) = owners();
    NodeKey::construct(
        "pkg\"é".to_owned(),
        vec![PathSegment::Text("a\n".to_owned())],
        ordinal,
        &bounds,
        &storage,
    )
    .expect("key")
}

fn nested_key() -> NodeKey {
    let (bounds, storage) = owners();
    NodeKey::construct(
        "pkg".to_owned(),
        vec![
            PathSegment::Text(String::new()),
            PathSegment::Node(key(1)),
            PathSegment::Node(
                NodeKey::construct(
                    "pkg".to_owned(),
                    vec![PathSegment::Node(key(2))],
                    3,
                    &bounds,
                    &storage,
                )
                .expect("nested"),
            ),
        ],
        4,
        &bounds,
        &storage,
    )
    .expect("nested key")
}

fn owners() -> (filament_exact::Bounds, filament_exact::StorageBudget) {
    (
        filament_exact::Bounds::new(
            fsl_foundation::setting::default_value_limits(),
            filament_exact::Cancel::new(),
        ),
        filament_exact::StorageBudget::new(filament_exact::StorageClass::Workspace, 1 << 24),
    )
}

fn quantity(numerator: &str, denominator: &str, unit: UnitId) -> Quantity {
    let (bounds, storage) = owners();
    Quantity::new(
        Rational::from_parts(&int(numerator), &int(denominator), &bounds, &storage)
            .expect("bounded rational"),
        unit,
    )
}

fn variant(case: &str) -> VariantId {
    let (bounds, storage) = owners();
    VariantId::construct(key(9), case.to_owned(), &bounds, &storage).expect("bounded enum variant")
}

fn text_type(minimum: u64, maximum: u64, profile: TextProfile) -> TextType {
    TextType::new(minimum, maximum, profile).expect("text type")
}

fn compound() -> UnitId {
    let (bounds, storage) = owners();
    let left = key(5);
    let right = nested_key();
    let left_exponent = int("-2");
    let right_exponent = int("3");
    filament_semantic_value::unit::compound_unit_id(
        [(&left, &left_exponent), (&right, &right_exponent)],
        filament_semantic_value::semantic_node::IDENTITY_LIMITS,
        &bounds,
        &storage,
    )
    .expect("bounded compound unit")
    .expect("valid compound unit")
}

/// One value per `ValueType` variant (twenty), plus the distinct shapes inside a variant
/// (carriers, units, bounds) and nested wrappers.
fn every_variant() -> Vec<ValueType> {
    let (bounds, storage) = owners();
    let decimal = DecimalType::from_bounds(
        int("-100000000000000000000000000000000000000"),
        int("100"),
        0,
        2,
        RoundingMode::NearestEven,
        &bounds,
        &storage,
    )
    .expect("bounded decimal")
    .expect("well-typed decimal");
    let rational =
        RationalDomain::construct(interval("-3", "4"), interval("1", "9"), &bounds, &storage)
            .expect("bounded rational domain");
    let original = OriginalDeclarationKey::construct("p".into(), "n".into(), &bounds, &storage)
        .expect("bounded original declaration");
    let reference = EffectiveId::construct(None, original, &bounds, &storage)
        .expect("bounded effective identity");
    let original = OriginalDeclarationKey::construct("q".into(), "m\t".into(), &bounds, &storage)
        .expect("bounded original declaration");
    let reference = EffectiveId::construct(Some(&reference), original, &bounds, &storage)
        .expect("bounded effective identity");
    vec![
        ValueType::Boolean,
        ValueType::Integer,
        ValueType::Int(interval("-5", "100000000000000000000000000000000000000")),
        ValueType::Rational(
            rational
                .checked_copy(&bounds, &storage)
                .expect("bounded rational copy"),
        ),
        ValueType::Decimal(
            decimal
                .checked_copy(&bounds, &storage)
                .expect("bounded decimal copy"),
        ),
        ValueType::Float(FloatType::new(
            IeeeWidth::Binary32,
            RoundingMode::TowardZero,
        )),
        ValueType::Float(FloatType::exact(IeeeWidth::Binary64)),
        ValueType::Quantity(UnitId::Declared(key(6))),
        ValueType::Quantity(compound()),
        ValueType::carried_quantity(
            CarriedQuantityType::new(
                compound(),
                QuantityCarrier::Decimal(
                    decimal
                        .checked_copy(&bounds, &storage)
                        .expect("bounded decimal copy"),
                ),
            ),
            &bounds,
            &storage,
        )
        .expect("bounded carried quantity"),
        ValueType::carried_quantity(
            CarriedQuantityType::new(
                compound(),
                QuantityCarrier::Integer {
                    domain: interval("0", "9"),
                    rounding: RoundingMode::TowardNegative,
                },
            ),
            &bounds,
            &storage,
        )
        .expect("bounded carried quantity"),
        ValueType::carried_quantity(
            CarriedQuantityType::new(compound(), QuantityCarrier::Rational(rational)),
            &bounds,
            &storage,
        )
        .expect("bounded carried quantity"),
        ValueType::Text(TextType::new(0, 16, TextProfile::Nfc).expect("text")),
        ValueType::Text(TextType::new(2, 2, TextProfile::BinaryUtf8).expect("text")),
        ValueType::String,
        ValueType::Bytes,
        ValueType::JsonObject,
        ValueType::Uuid,
        ValueType::Timestamp,
        ValueType::Enum(
            EnumShape::construct(
                true,
                vec![variant("low"), variant("high")],
                &bounds,
                &storage,
            )
            .expect("bounded enum shape"),
        ),
        ValueType::option(ValueType::Boolean, &bounds, &storage).expect("bounded option"),
        ValueType::Composite(nested_key()),
        ValueType::collection(
            CollectionType::new(
                CollectionKind::OrderedSet,
                ValueType::Integer,
                Some(CardinalityBound::new(1, 3).expect("bound")),
            ),
            &bounds,
            &storage,
        )
        .expect("bounded collection"),
        ValueType::collection(
            CollectionType::new(CollectionKind::Bag, ValueType::Boolean, None),
            &bounds,
            &storage,
        )
        .expect("bounded collection"),
        ValueType::map(
            MapType::new(
                ValueType::String,
                ValueType::option(ValueType::Integer, &bounds, &storage).expect("bounded option"),
                Some(CardinalityBound::at_most(4)),
            )
            .expect("map"),
            &bounds,
            &storage,
        )
        .expect("bounded map"),
        ValueType::bounded_quantity(
            BoundedQuantityType::construct(
                UnitId::Declared(key(10)),
                Some(quantity("-1", "3", UnitId::Declared(key(10)))),
                None,
                &bounds,
                &storage,
            )
            .expect("bounded quantity type"),
            &bounds,
            &storage,
        )
        .expect("bounded quantity"),
        ValueType::Reference(reference),
        ValueType::Population(Some(7)),
        ValueType::Population(None),
        ValueType::ClockReference,
        ValueType::option(
            ValueType::collection(
                CollectionType::new(
                    CollectionKind::Sequence,
                    ValueType::map(
                        MapType::new(ValueType::Uuid, ValueType::Composite(key(11)), None)
                            .expect("map"),
                        &bounds,
                        &storage,
                    )
                    .expect("bounded map"),
                    None,
                ),
                &bounds,
                &storage,
            )
            .expect("bounded collection"),
            &bounds,
            &storage,
        )
        .expect("bounded option"),
    ]
}

fn variant_name(value: &ValueType) -> &'static str {
    match value {
        ValueType::Boolean => "Boolean",
        ValueType::Integer => "Integer",
        ValueType::Int(_) => "Int",
        ValueType::Rational(_) => "Rational",
        ValueType::Decimal(_) => "Decimal",
        ValueType::Float(_) => "Float",
        ValueType::Quantity(_) => "Quantity",
        ValueType::CarriedQuantity(_) => "CarriedQuantity",
        ValueType::Text(_) => "Text",
        ValueType::String => "String",
        ValueType::Bytes => "Bytes",
        ValueType::JsonObject => "JsonObject",
        ValueType::ClockReference => "ClockReference",
        ValueType::Uuid => "Uuid",
        ValueType::Timestamp => "Timestamp",
        ValueType::Enum(_) => "Enum",
        ValueType::Option(_) => "Option",
        ValueType::Composite(_) => "Composite",
        ValueType::Collection(_) => "Collection",
        ValueType::Map(_) => "Map",
        ValueType::BoundedQuantity(_) => "BoundedQuantity",
        ValueType::Reference(_) => "Reference",
        ValueType::Population(_) => "Population",
    }
}

/// A value's kind and structural hash. Its `Debug` names only the kind outside the kernel's own
/// test build, so it cannot tell two bounds apart.
fn description(value: &ValueType) -> String {
    let mut hasher = DefaultHasher::new();
    value.hash(&mut hasher);
    format!("{value:?}:{:016x}", hasher.finish())
}

/// The scratch crate that rebuilds every rendered expression and prints each value's
/// [`description`].
fn rebuilt_descriptions(name: &str, expressions: &[String]) -> String {
    let base = std::env::var_os("CARGO_TARGET_DIR").map_or_else(
        || Path::new(env!("CARGO_MANIFEST_DIR")).join("target"),
        std::path::PathBuf::from,
    );
    let directory = base.join(format!("kani-descriptor-roundtrip-{name}"));
    let _ = std::fs::remove_dir_all(&directory);
    std::fs::create_dir_all(directory.join("src")).expect("scratch directory");
    std::fs::write(
        directory.join("Cargo.toml"),
        format!(
            "[package]\nname = \"kani-descriptor-roundtrip-{}\"\nversion = \"0.0.0\"\nedition = \"2021\"\npublish = false\n\n[dependencies]\nfilament-exact = {{ {} }}\n\n[workspace]\n",
            name,
            crate::core::profile::EXACT_DEPENDENCY_SOURCE
        ),
    )
    .expect("scratch manifest");
    std::fs::copy(
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../Cargo.lock"),
        directory.join("Cargo.lock"),
    )
    .expect("seed the lock");
    std::fs::write(
        directory.join("src/main.rs"),
        format!(
            "use filament_exact as exact;\nfn rebuilt<T, E>(result: Result<T, E>) -> T {{ match result {{ Ok(value) => value, Err(_) => panic!(\"rebuild failed\") }} }}\nfn main() {{\n    let bounds = &exact::Bounds::new(exact::ValueLimits {{ {limits} }}, exact::Cancel::new());\n    let storage = &exact::StorageBudget::new(exact::StorageClass::Workspace, 1 << 28);\n    let values: Vec<exact::ValueType> = vec![{}];\n    for value in &values {{ let mut hasher = std::collections::hash_map::DefaultHasher::new(); std::hash::Hash::hash(value, &mut hasher); print!(\"{{value:?}}:{{:016x}}\\u{{1f}}\", std::hash::Hasher::finish(&hasher)); }}\n}}\n",
            expressions.join(",\n        "),
            limits = crate::oracle::function::kani_harness::body_limit_fields()
        ),
    )
    .expect("scratch main");
    // Adapt the seeded lock to the scratch package offline, then require it unchanged.
    let adapted = Command::new(env!("CARGO"))
        .args(["metadata", "--offline", "--format-version", "1"])
        .env("CARGO_TARGET_DIR", &base)
        .current_dir(&directory)
        .output()
        .expect("adapt the seeded lock");
    assert!(
        adapted.status.success(),
        "lock adaptation failed:\n{}",
        String::from_utf8_lossy(&adapted.stderr)
    );
    let output = Command::new(env!("CARGO"))
        .args(["run", "--locked", "--offline", "--quiet"])
        .env("CARGO_TARGET_DIR", &base)
        .current_dir(&directory)
        .output()
        .expect("run the scratch crate");
    assert!(
        output.status.success(),
        "rendered descriptors failed to build or rebuild:\n{}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout).expect("utf8 output")
}

/// FR-021-AC-44: the renderer covers every `ValueType` variant, and each rendered expression
/// rebuilds, through the public constructors alone, a value whose description equals the
/// original's.
#[trace("TC-031", "FR-021-AC-44")]
#[test]
fn every_value_type_variant_rebuilds_from_its_rendered_descriptor() {
    let values = every_variant();
    let covered: std::collections::BTreeSet<_> = values.iter().map(variant_name).collect();
    assert_eq!(covered.len(), 23, "every variant has a case: {covered:?}");
    let expressions = values
        .iter()
        .map(|value| value_type(value).expect("every variant renders"))
        .collect::<Vec<_>>();
    for expression in &expressions {
        syn::parse_str::<syn::Expr>(expression).expect("rendered descriptor is an expression");
    }
    let printed = rebuilt_descriptions("all", &expressions);
    let rebuilt: Vec<&str> = printed.trim_end_matches('\u{1f}').split('\u{1f}').collect();
    assert_eq!(rebuilt.len(), values.len());
    for (value, rebuilt) in values.iter().zip(rebuilt) {
        assert_eq!(description(value), rebuilt, "{}", variant_name(value));
    }
}

/// The round trip can fail: a renderer that drops a part yields a differently described value.
#[trace("TC-031", "FR-021-AC-44")]
#[test]
fn the_round_trip_distinguishes_a_dropped_part() {
    let original = ValueType::Int(interval("0", "9"));
    let expression = value_type(&original).expect("renders");
    let mutated = expression.replace("\"9\"", "\"8\"");
    assert_ne!(expression, mutated, "the mutation changed the rendering");
    let printed = rebuilt_descriptions("mutated", &[mutated]);
    assert_ne!(
        description(&original),
        printed.trim_end_matches('\u{1f}'),
        "a changed bound rebuilds a different value"
    );
}

#[test]
fn node_keys_render_without_recursion_at_depth() {
    let (bounds, storage) = owners();
    let mut key = NodeKey::construct(
        "deep".to_owned(),
        vec![PathSegment::Text("leaf".to_owned())],
        0,
        &bounds,
        &storage,
    )
    .expect("leaf");
    for ordinal in 1..2_000u64 {
        key = NodeKey::construct(
            "deep".to_owned(),
            vec![PathSegment::Node(key)],
            ordinal,
            &bounds,
            &storage,
        )
        .expect("wrapper");
    }
    let rendered = node_key(&key).expect("a deep key renders");
    assert_eq!(
        rendered.matches("exact::NodeKey::construct(").count(),
        2_000
    );
}
