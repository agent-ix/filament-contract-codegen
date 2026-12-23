//! Agreement support for composite equality (FR-018-AC-2, AC-8, AC-9,
//! AC-11): direct Contract Runtime execution and generated oracles.
//!
//! Each original vector is run against an independent direct FSV environment and the
//! actual emitted prepared oracle. The fixture recompiles its retained original source
//! through the public replay facade solely to obtain genuine identities and complete enum
//! membership; it does not claim a third FSL value-oracle or proof leg. Semantic outcomes
//! must agree under equivalent request bounds and storage budgets.

#![allow(dead_code, unused_imports)]

/// The exact source case used by this scratch run, admitted independently through the public root.
pub fn context() -> &'static fsl_replay::AdmittedContext {
    static ORIGINAL: std::sync::OnceLock<fsl_replay::EmittedUnit<fsl_replay::AdmittedContext>> =
        std::sync::OnceLock::new();
    ORIGINAL
        .get_or_init(|| {
            let case = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/case-mode"))
                .expect("host retained original source case");
            crate::fixture::compile(&case)
        })
        .context()
}

/// Direct runtime and generated oracle agree under equivalent request owners.
macro_rules! agree2 {
    (
        limits: $limits:expr,
        setup: { $($setup:tt)* },
        direct: |$bounds:ident, $storage:ident| $direct:expr,
        generated: |$gbounds:ident, $gstorage:ident| $generated:expr $(,)?
    ) => {{
        #[allow(unused_imports)]
        use self::support::rt_side::*;
        $($setup)*
        let limits = $limits;
        let runtime = with_owners(limits, |$bounds, $storage| $direct);
        let generated = with_owners(limits, |$gbounds, $gstorage| $generated);
        assert_eq!(generated, runtime, "generated oracle disagrees with direct runtime");
    }};
}

/// Helpers whose source is identical on both sides; only the imported types
/// differ.
macro_rules! shared_helpers {
    () => {
        pub const UNLIMITED: ValueLimits = ValueLimits {
            integer_bits: u64::MAX,
            decimal_digits: u64::MAX,
            scale_expansion: u64::MAX,
            text_input_bytes: u64::MAX,
            text_scalars: u64::MAX,
            normalized_scalars: u64::MAX,
            unit_edges: u64::MAX,
            value_occurrences: u64::MAX,
        };

        /// `ValueLimits` in field order.
        pub fn limits(v: [u64; 8]) -> ValueLimits {
            ValueLimits {
                integer_bits: v[0],
                decimal_digits: v[1],
                scale_expansion: v[2],
                text_input_bytes: v[3],
                text_scalars: v[4],
                normalized_scalars: v[5],
                unit_edges: v[6],
                value_occurrences: v[7],
            }
        }

        /// Unlimited request owners, for preparing fixture values and descriptors.
        pub fn owners() -> (Bounds, StorageBudget) {
            (
                Bounds::new(UNLIMITED, Cancel::new()),
                StorageBudget::new(StorageClass::Workspace, u64::MAX),
            )
        }

        /// Evaluate once with request-owned bounds and storage.
        pub fn with_owners<T>(
            limits: ValueLimits,
            run: impl FnOnce(&Bounds, &StorageBudget) -> T,
        ) -> T {
            let bounds = Bounds::new(limits, Cancel::new());
            let storage = StorageBudget::new(StorageClass::Workspace, u64::MAX);
            run(&bounds, &storage)
        }

        pub fn node_key(code: u32) -> NodeKey {
            let name = match code {
                super::super::package::R_POINT => "Point",
                super::super::package::TUP_PAIR => "Pair",
                super::super::package::R_SELF => "SelfRecord",
                super::super::package::R_PAIR_OF_POINTS => "PairOfPoints",
                other => panic!("no declared agreement type for code {other}"),
            };
            super::context()
                .composites()
                .find(|declaration| {
                    declaration
                        .qualified_name()
                        .iter()
                        .map(|part| part.as_str())
                        .eq([name])
                })
                .expect("the selected original source declares this exact type")
                .key()
                .clone()
        }

        pub fn composite_type(code: u32) -> ValueType {
            ValueType::Composite(node_key(code))
        }

        pub fn interval(lower: i64, upper: i64) -> IntegerInterval {
            let (bounds, storage) = owners();
            IntegerInterval::construct(
                Integer::from(lower),
                Integer::from(upper),
                &bounds,
                &storage,
            )
            .unwrap()
        }

        pub fn integer_range(lower: i64, upper: i64) -> ValueType {
            ValueType::Int(interval(lower, upper))
        }

        pub fn option_type(payload: ValueType) -> ValueType {
            let (bounds, storage) = owners();
            ValueType::option(payload, &bounds, &storage).unwrap()
        }

        /// The corpus's admitted Integer range, also used by option and sequence elements.
        pub fn corpus_integer_type() -> ValueType {
            integer_range(-100, 100)
        }

        /// `Rational[num_lo, num_hi; den_lo, den_hi]` -- codegen#83's
        /// `admits_equality_conversion` `Rational -> *` rows.
        pub fn rational_type(num_lo: i64, num_hi: i64, den_lo: i64, den_hi: i64) -> ValueType {
            let (bounds, storage) = owners();
            ValueType::Rational(
                RationalDomain::construct(
                    interval(num_lo, num_hi),
                    interval(den_lo, den_hi),
                    &bounds,
                    &storage,
                )
                .unwrap(),
            )
        }

        pub fn rational_value(numerator: i64, denominator: i64) -> Value {
            let (bounds, storage) = owners();
            Value::Rational(
                Rational::from_parts(
                    &Integer::from(numerator),
                    &Integer::from(denominator),
                    &bounds,
                    &storage,
                )
                .unwrap(),
            )
        }

        /// `Decimal[lower, upper; min_scale, max_scale; nearest-even]`.
        pub fn decimal_type(lower: i64, upper: i64, min_scale: u64, max_scale: u64) -> ValueType {
            let (bounds, storage) = owners();
            ValueType::Decimal(
                DecimalType::from_bounds(
                    Integer::from(lower),
                    Integer::from(upper),
                    min_scale,
                    max_scale,
                    RoundingMode::NearestEven,
                    &bounds,
                    &storage,
                )
                .unwrap()
                .unwrap(),
            )
        }

        pub fn decimal_value(coefficient: i64) -> Value {
            let (bounds, storage) = owners();
            Value::Decimal(
                Decimal::from_coefficient(Integer::from(coefficient), 0, &bounds, &storage)
                    .unwrap(),
            )
        }

        pub fn type_environment(declarations: Vec<CompositeDeclaration>) -> TypeEnvironment {
            let (bounds, storage) = owners();
            TypeEnvironment::bounded(
                declarations,
                core::iter::empty::<ObjectTypeDeclaration>(),
                TypeEnvironmentLimits::default(),
                &bounds,
                &storage,
            )
            .unwrap()
        }

        // ---- environments, one per corpus shape --------------------------
        //
        // Declared directly against `CompositeDeclaration`, `FieldDeclaration`
        // and `NodeKey` rather than read back from the generated crate
        // (which only ever produces `filament_contract_runtime::exact::TypeEnvironment`),
        // so this expands under `rt_side` into a Contract Runtime environment
        // built the same way the direct-call leg builds its own.

        /// R_POINT: `{ x: Integer, y: Integer }`.
        pub fn environment_record() -> TypeEnvironment {
            type_environment(vec![CompositeDeclaration::new(
                node_key(super::super::package::R_POINT),
                "R_POINT",
                CompositeShape::Record(vec![
                    FieldDeclaration::new("x", ValueType::Integer, Presence::Required),
                    FieldDeclaration::new("y", ValueType::Integer, Presence::Required),
                ]),
            )])
        }

        /// TUP_PAIR: `(Int[-100, 100], Text[0, 16; nfc])`.
        pub fn environment_tuple() -> TypeEnvironment {
            type_environment(vec![CompositeDeclaration::new(
                node_key(super::super::package::TUP_PAIR),
                "TUP_PAIR",
                CompositeShape::Tuple(vec![
                    corpus_integer_type(),
                    ValueType::Text(TextType::new(0, 16, TextProfile::Nfc).unwrap()),
                ]),
            )])
        }

        /// `Option<Integer>`: no composite declaration needed.
        pub fn environment_option() -> TypeEnvironment {
            type_environment(Vec::new())
        }

        /// A sequence of `Integer`: no composite declaration needed.
        pub fn environment_collection() -> TypeEnvironment {
            type_environment(Vec::new())
        }

        /// R_SELF: `{ next: R_SELF? }`, a one-node self-recursion.
        pub fn environment_self() -> TypeEnvironment {
            type_environment(vec![CompositeDeclaration::new(
                node_key(super::super::package::R_SELF),
                "R_SELF",
                CompositeShape::Record(vec![FieldDeclaration::new(
                    "next",
                    composite_type(super::super::package::R_SELF),
                    Presence::Optional,
                )]),
            )])
        }

        /// R_PAIR_OF_POINTS: `{ a: R_POINT, b: R_POINT }`, alongside R_POINT
        /// itself.
        pub fn environment_pair_of_points() -> TypeEnvironment {
            type_environment(vec![
                CompositeDeclaration::new(
                    node_key(super::super::package::R_POINT),
                    "R_POINT",
                    CompositeShape::Record(vec![
                        FieldDeclaration::new("x", ValueType::Integer, Presence::Required),
                        FieldDeclaration::new("y", ValueType::Integer, Presence::Required),
                    ]),
                ),
                CompositeDeclaration::new(
                    node_key(super::super::package::R_PAIR_OF_POINTS),
                    "R_PAIR_OF_POINTS",
                    CompositeShape::Record(vec![
                        FieldDeclaration::new(
                            "a",
                            composite_type(super::super::package::R_POINT),
                            Presence::Required,
                        ),
                        FieldDeclaration::new(
                            "b",
                            composite_type(super::super::package::R_POINT),
                            Presence::Required,
                        ),
                    ]),
                ),
            ])
        }

        pub fn record(
            environment: &TypeEnvironment,
            key: NodeKey,
            fields: Vec<(&str, FieldValue)>,
        ) -> Value {
            let (bounds, storage) = owners();
            environment.record(key, fields, &bounds, &storage).unwrap()
        }

        pub fn record_point(environment: &TypeEnvironment, x: i64, y: i64) -> Value {
            record(
                environment,
                node_key(super::super::package::R_POINT),
                vec![
                    ("x", FieldValue::Present(Value::Integer(Integer::from(x)))),
                    ("y", FieldValue::Present(Value::Integer(Integer::from(y)))),
                ],
            )
        }

        pub fn record_pair_of_points(environment: &TypeEnvironment, a: Value, b: Value) -> Value {
            record(
                environment,
                node_key(super::super::package::R_PAIR_OF_POINTS),
                vec![("a", FieldValue::Present(a)), ("b", FieldValue::Present(b))],
            )
        }

        pub fn record_self(environment: &TypeEnvironment, next: FieldValue) -> Value {
            record(
                environment,
                node_key(super::super::package::R_SELF),
                vec![("next", next)],
            )
        }

        pub fn text_value(text: &str) -> Value {
            let (bounds, storage) = owners();
            let payload = TextPayload::construct(text, None, &bounds, &storage).unwrap();
            let text_type = TextType::new(0, 16, TextProfile::Nfc).unwrap();
            Value::Text(
                admit_text(&payload, &text_type, &bounds, &storage)
                    .completed()
                    .unwrap(),
            )
        }

        pub fn tuple_pair(environment: &TypeEnvironment, n: i64, text: &str) -> Value {
            let (bounds, storage) = owners();
            environment
                .tuple(
                    node_key(super::super::package::TUP_PAIR),
                    vec![Value::Integer(Integer::from(n)), text_value(text)],
                    &bounds,
                    &storage,
                )
                .unwrap()
        }

        pub fn option_value(payload_type: ValueType, payload: Option<Value>) -> Value {
            let (bounds, storage) = owners();
            OptionValue::construct(payload_type, payload, &bounds, &storage)
                .completed()
                .unwrap()
        }

        pub fn option_int(value: Option<i64>) -> Value {
            option_value(
                corpus_integer_type(),
                value.map(|n| Value::Integer(Integer::from(n))),
            )
        }

        pub fn sequence_type() -> CollectionType {
            CollectionType::new(
                CollectionKind::Sequence,
                corpus_integer_type(),
                Some(CardinalityBound::new(0, 8).unwrap()),
            )
        }

        pub fn sequence_value_type() -> ValueType {
            let (bounds, storage) = owners();
            ValueType::collection(sequence_type(), &bounds, &storage).unwrap()
        }

        pub fn sequence_int(elements: &[i64]) -> Value {
            let occurrences = elements
                .iter()
                .map(|n| Value::Integer(Integer::from(*n)))
                .collect();
            let (bounds, storage) = owners();
            form_collection(&sequence_type(), occurrences, &bounds, &storage)
                .completed()
                .unwrap()
        }

        /// The original source's complete admitted Phase shape.
        pub fn enum_status_type() -> ValueType {
            let declaration = enum_status();
            let actual = super::context()
                .enums()
                .find(|item| {
                    item.qualified_name()
                        .iter()
                        .map(|part| part.as_str())
                        .eq(["Phase"])
                })
                .expect("the original enum source");
            let (bounds, storage) = owners();
            let variants = actual
                .cases()
                .iter()
                .map(|case| declaration.member(case.case().as_str()).variant())
                .collect();
            ValueType::Enum(
                EnumShape::construct(actual.is_ordered(), variants, &bounds, &storage).unwrap(),
            )
        }

        pub fn enum_members() -> filament_semantic_value::enumeration::EnumMemberIndex {
            let (bounds, storage) = owners();
            let mut index = filament_semantic_value::enumeration::EnumMemberIndex::default();
            for actual in super::context().enums() {
                let declaration = EnumDeclaration::new(
                    actual.key().clone(),
                    actual.is_ordered(),
                    actual
                        .cases()
                        .iter()
                        .map(|case| case.case().as_str().to_owned())
                        .collect(),
                    &bounds,
                    &storage,
                )
                .unwrap()
                .expect("genuine full enum declaration");
                for case in actual.cases() {
                    index
                        .record(
                            declaration
                                .member(case.case().as_str(), case.key().clone(), &bounds, &storage)
                                .unwrap()
                                .expect("actual admitted member"),
                            &bounds,
                            &storage,
                        )
                        .unwrap();
                }
            }
            index
        }

        /// An operand's static type for a direct `check_equality` call: a
        /// source type and, for a `convert<T>` operand, its conversion
        /// target — the same shape
        /// `filament_contract_codegen::composite_equality::EqualityOperandDescriptor`
        /// requests. [`direct_equality`] needs this, rather than a bare
        /// `ValueType`, to express a `converted` operand (FR-018-AC-2's
        /// conversion-ordering mutation has nothing to swap without one).
        pub struct DirectOperand {
            source: ValueType,
            target: Option<ValueType>,
        }

        /// An operand of static type `source`, applying no conversion.
        pub fn operand_typed(source: ValueType) -> DirectOperand {
            DirectOperand {
                source,
                target: None,
            }
        }

        /// An operand `convert<target>(e)` for `e` of static type `source`.
        pub fn operand_converted(source: ValueType, target: ValueType) -> DirectOperand {
            DirectOperand {
                source,
                target: Some(target),
            }
        }

        /// `TypeEnvironment::check_equality` plus `CheckedEquality::evaluate`,
        /// invoked directly and driven from the request's own operator and
        /// operand descriptors (FR-018-AC-2, AC-3): no `check_type` guard,
        /// since none of this file's requests are refused by the
        /// environment, so the corresponding oracle's guard never takes its
        /// early-return branch either.
        pub fn direct_equality(
            environment: &TypeEnvironment,
            operator: EqualityOperator,
            left: DirectOperand,
            right: DirectOperand,
            left_value: &Value,
            right_value: &Value,
            bounds: &Bounds,
            storage: &StorageBudget,
        ) -> Outcome<bool> {
            let left_operand = match left.target {
                Some(target) => EqualityOperand::converted(left.source, target),
                None => EqualityOperand::typed(left.source),
            };
            let right_operand = match right.target {
                Some(target) => EqualityOperand::converted(right.source, target),
                None => EqualityOperand::typed(right.source),
            };
            let checked = match environment.check_equality(
                operator,
                left_operand,
                right_operand,
                &enum_members(),
                bounds,
                storage,
            ) {
                Ok(checked) => checked,
                Err(EqualityCheckError::Stopped(stop)) => return Outcome::Stopped(stop),
                Err(EqualityCheckError::IllTyped(error)) => {
                    return Outcome::Stopped(Stop::Semantic(SemanticStop::Refused(
                        Refusal::CheckedInvariant {
                            cause: CheckedInvariantCause::GeneratedEqualityCheckRejected {
                                cause: error.cause,
                            },
                        },
                    )))
                }
            };
            checked.evaluate(environment, left_value, right_value, bounds, storage)
        }
    };
}

pub mod rt_side {
    pub use filament_exact::*;
    pub use filament_semantic_value::declaration::{
        CompositeDeclaration, CompositeShape, EqualityCheckError, EqualityOperand,
        EqualityOperator, FieldDeclaration, ObjectTypeDeclaration, TypeEnvironment,
        TypeEnvironmentLimits,
    };
    pub use filament_semantic_value::enumeration::{EnumDeclaration, EnumValue};
    shared_helpers!();

    /// Genuine original Phase declaration, including every admitted case key and canonical rank.
    pub struct EnumStatus {
        declaration: EnumDeclaration,
        admitted: fsl_replay::AdmittedEnum,
    }

    pub fn enum_status() -> EnumStatus {
        let admitted = super::context()
            .enums()
            .find(|item| {
                item.qualified_name()
                    .iter()
                    .map(|part| part.as_str())
                    .eq(["Phase"])
            })
            .expect("the original source declared Phase")
            .clone();
        let (bounds, storage) = owners();
        let declaration = EnumDeclaration::new(
            admitted.key().clone(),
            admitted.is_ordered(),
            admitted
                .cases()
                .iter()
                .map(|case| case.case().as_str().to_owned())
                .collect(),
            &bounds,
            &storage,
        )
        .unwrap()
        .expect("real original enum declaration");
        EnumStatus {
            declaration,
            admitted,
        }
    }

    impl EnumStatus {
        pub fn member(&self, case: &str) -> EnumValue {
            let (bounds, storage) = owners();
            let name =
                Identifier::construct(case.to_owned(), &bounds, &storage).expect("case identifier");
            let actual = super::context()
                .enum_case(self.admitted.key(), &name)
                .expect("real admitted case");
            self.declaration
                .member(case, actual.key().clone(), &bounds, &storage)
                .unwrap()
                .expect("member belongs to original declaration")
        }
        pub fn value(&self, case: &str) -> Value {
            let (bounds, storage) = owners();
            let member = self.member(case);
            Value::Enum(
                EnumMember::construct(
                    member.variant(),
                    u32::try_from(member.position()).expect("original rank fits u32"),
                    &bounds,
                    &storage,
                )
                .unwrap(),
            )
        }
    }
}
