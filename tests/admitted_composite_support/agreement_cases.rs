// SPDX-License-Identifier: AGPL-3.0-or-later
//! Generated composite oracle versus independent FSV, with genuine source identities.
#[path = "fixture.rs"]
mod fixture;
mod generated {
    include!(concat!(env!("CARGO_MANIFEST_DIR"), "/src/lib.rs"));
    include!(concat!(env!("CARGO_MANIFEST_DIR"), "/names.rs"));

    fn wire(key: &exact::NodeKey) -> filament_contract_model::CheckedNodeId {
        wire_view(key.view())
    }

    fn wire_view(key: exact::NodeKeyView<'_>) -> filament_contract_model::CheckedNodeId {
        filament_contract_model::CheckedNodeId {
            package: key.package().into(),
            path: key
                .path()
                .map(|segment| match segment {
                    exact::PathSegmentView::Text(name) => {
                        filament_contract_model::CheckedNodePathSegment::Name(name.into())
                    }
                    exact::PathSegmentView::Node(child) => {
                        filament_contract_model::CheckedNodePathSegment::Node(std::sync::Arc::new(
                            wire_view(child),
                        ))
                    }
                })
                .collect(),
            ordinal: key.ordinal(),
        }
    }

    #[ix_trace_rs::trace(
        "FR-018-AC-8",
        "FR-018-AC-39",
        "FR-018-AC-42",
        "FR-018-AC-46",
        "TC-029"
    )]
    #[test]
    fn real_lookup_refusals_and_retained_metadata_remain_distinct() {
        let (compiled, libraries) = super::compilation();
        let prepared = super::with_owners(|bounds, storage| {
            environment_holder_same(Some(compiled.context()), bounds, storage)
        })
        .expect("bound original package");
        let lookup = |id, name: &[&str], form| {
            super::with_owners(|bounds, storage| {
                lookup_composite_key(prepared.context, id, name, form, bounds, storage)
            })
        };
        let unknown = super::with_owners(|bounds, storage| {
            exact::NodeKey::construct(
                "unknown".to_owned(),
                vec![exact::PathSegment::Text("absent".to_owned())],
                0,
                bounds,
                storage,
            )
        })
        .expect("structural unknown key");
        assert!(
            matches!(lookup(wire(&unknown), &["Absent"], fsl_replay::AdmittedCompositeForm::Record),
            Err(EnvironmentError::Lookup(fsl_replay::AdmittedLookupRefusal::Unknown { declaration, case: None })) if declaration == unknown)
        );
        let marker = compiled.context().enums().next().expect("actual own enum");
        let wrong = marker.key().clone();
        assert!(
            matches!(lookup(wire(&wrong), &["Marker"], fsl_replay::AdmittedCompositeForm::Record),
            Err(EnvironmentError::Lookup(fsl_replay::AdmittedLookupRefusal::WrongKind { declaration })) if declaration == wrong)
        );
        let leaf = &libraries
            .iter()
            .find(|(name, _)| name == "test/composites")
            .expect("real leaf")
            .1;
        for declaration in leaf.context().composites() {
            let key = declaration.node().clone();
            let names = declaration
                .qualified_name()
                .iter()
                .map(|part| part.as_str())
                .collect::<Vec<_>>();
            assert!(matches!(lookup(wire(&key), &names, declaration.form()),
                Err(EnvironmentError::Lookup(fsl_replay::AdmittedLookupRefusal::Foreign { declaration: actual, package }))
                if actual == key && package == leaf.context().package_name().clone()));
        }
        let pair = super::declaration(compiled.context(), "Pair");
        let key = pair.node().clone();
        assert_eq!(
            lookup(wire(&key), &["Pair"], pair.form()).expect("real wire resolves kernel key"),
            pair.key().clone()
        );
        assert!(matches!(
            lookup(wire(&key), &["WrongName"], pair.form()),
            Err(EnvironmentError::Reconstruction(
                ReconstructionError::Composite
            ))
        ));
        assert!(matches!(
            lookup(
                wire(&key),
                &["Pair"],
                fsl_replay::AdmittedCompositeForm::Record
            ),
            Err(EnvironmentError::Reconstruction(
                ReconstructionError::Composite
            ))
        ));
        assert!(matches!(super::with_owners(|bounds, storage| {
                lookup_composite_key(None, wire(&key), &["Pair"], pair.form(), bounds, storage)
            }),
            Err(EnvironmentError::MissingAdmittedContext { declaration }) if declaration == wire(&key)));
        let malformed = filament_contract_model::CheckedNodeId {
            package: "admitted-composites".into(),
            path: Vec::new(),
            ordinal: 0,
        };
        assert!(matches!(
            lookup(malformed, &["Pair"], pair.form()),
            Err(EnvironmentError::Reconstruction(
                ReconstructionError::Composite
            ))
        ));
    }

    #[ix_trace_rs::trace("FR-018-AC-8", "FR-018-AC-39", "FR-018-AC-42", "TC-029")]
    #[test]
    fn absent_wrong_or_tampered_capability_refuses_before_evaluation() {
        let (compiled, _) = super::compilation();
        assert!(matches!(
            super::with_owners(|bounds, storage| environment_holder_same(None, bounds, storage)),
            Err(EnvironmentError::MissingAdmittedContext { .. })
        ));
        let other = super::fixture::compile(
            super::fixture::SOURCE,
            &fsl_replay::DependencyInput::default(),
        );
        assert!(matches!(
            super::with_owners(|bounds, storage| {
                environment_holder_same(Some(other.context()), bounds, storage)
            }),
            Err(EnvironmentError::ContextPackageContentMismatch)
        ));
        let (environment, _) = super::environment(compiled.context());
        let value = super::values(&environment, compiled.context(), "Holder").remove(0);
        for fault in ["absent", "wrong", "item", "package", "recipe"] {
            let mut prepared = super::with_owners(|bounds, storage| {
                environment_holder_same(Some(compiled.context()), bounds, storage)
            })
            .expect("real preparation");
            match fault {
                "absent" => prepared.context = None,
                "wrong" => prepared.context = Some(other.context()),
                "item" => prepared.binding = "other-item",
                "package" => prepared.expected_name = "other-package",
                "recipe" => prepared.requires_context = false,
                _ => panic!("finite private mutation"),
            }
            let actual = super::with_owners(|bounds, storage| {
                oracle_holder_same(&prepared, &value, &value, bounds, storage)
            });
            assert_eq!(
                actual,
                exact::Outcome::Stopped(exact::Stop::Semantic(exact::SemanticStop::Refused(
                    exact::Refusal::CheckedInvariant {
                        cause:
                            exact::CheckedInvariantCause::GeneratedDescriptorReconstructionFailed
                    }
                ))),
                "{fault}"
            );
            // The generated capability guard refuses before evaluation.
        }
    }
}
use filament_exact::{
    Bounds, Cancel, FieldValue, Outcome, Presence, StorageBudget, StorageClass, Value, ValueLimits,
    ValueType,
};
use filament_semantic_value::declaration::{
    CompositeDeclaration, CompositeShape, EqualityOperand, EqualityOperator, FieldDeclaration,
    ObjectTypeDeclaration, TypeEnvironment, TypeEnvironmentLimits,
};
use fsl_replay::{AdmittedComposite, AdmittedCompositeForm, AdmittedContext, EmittedUnit};
use ix_trace_rs::trace;

type Constructor = for<'ctx> fn(
    Option<&'ctx AdmittedContext>,
    &Bounds,
    &StorageBudget,
) -> Result<
    generated::PreparedEqualityEnvironment<'ctx>,
    generated::EnvironmentError,
>;
type Oracle = fn(
    &generated::PreparedEqualityEnvironment<'_>,
    &Value,
    &Value,
    &Bounds,
    &StorageBudget,
) -> Outcome<bool>;
const LIMITS: ValueLimits = ValueLimits {
    integer_bits: u64::MAX,
    decimal_digits: u64::MAX,
    scale_expansion: u64::MAX,
    text_input_bytes: u64::MAX,
    text_scalars: u64::MAX,
    normalized_scalars: u64::MAX,
    unit_edges: u64::MAX,
    value_occurrences: u64::MAX,
};

fn compilation() -> (
    EmittedUnit<AdmittedContext>,
    Vec<(String, EmittedUnit<AdmittedContext>)>,
) {
    let mode = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/context-mode"))
        .expect("retained source choice");
    match mode.as_str() {
        "direct" => fixture::imported(false),
        "transitive" => fixture::imported(true),
        other => panic!("unknown source choice {other}"),
    }
}
fn declaration<'a>(context: &'a AdmittedContext, name: &str) -> &'a AdmittedComposite {
    context
        .composites()
        .find(|item| {
            item.qualified_name()
                .iter()
                .map(|part| part.as_str())
                .eq([name])
        })
        .expect("actual declaration")
}
fn environment(
    context: &AdmittedContext,
) -> (
    TypeEnvironment,
    filament_semantic_value::enumeration::EnumMemberIndex,
) {
    let pair = declaration(context, "Pair");
    let declarations = ["Pair", "OtherPair", "Holder", "OtherHolder"]
        .into_iter()
        .map(|name| {
            let actual = declaration(context, name);
            let shape = match actual.form() {
                AdmittedCompositeForm::Union => {
                    panic!("the independent record/tuple fixture cannot contain a Union")
                }
                AdmittedCompositeForm::Tuple => {
                    CompositeShape::Tuple(vec![ValueType::Boolean, ValueType::Boolean])
                }
                AdmittedCompositeForm::Record => CompositeShape::Record(vec![
                    FieldDeclaration::new("flag", ValueType::Boolean, Presence::Required),
                    FieldDeclaration::new(
                        "pair",
                        ValueType::Composite(pair.key().clone()),
                        Presence::Required,
                    ),
                ]),
            };
            CompositeDeclaration::new(actual.key().clone(), name, shape)
        });
    (
        with_owners(|bounds, storage| {
            TypeEnvironment::bounded(
                declarations,
                core::iter::empty::<ObjectTypeDeclaration>(),
                TypeEnvironmentLimits::default(),
                bounds,
                storage,
            )
        })
        .expect("independent real closed environment"),
        Default::default(),
    )
}
fn values(environment: &TypeEnvironment, context: &AdmittedContext, name: &str) -> Vec<Value> {
    let actual = declaration(context, name);
    let pairs = [false, true]
        .into_iter()
        .flat_map(|a| [false, true].into_iter().map(move |b| (a, b)))
        .collect::<Vec<_>>();
    match actual.form() {
        AdmittedCompositeForm::Union => {
            panic!("the independent record/tuple value fixture cannot contain a Union")
        }
        AdmittedCompositeForm::Tuple => pairs
            .into_iter()
            .map(|(a, b)| {
                with_owners(|bounds, storage| {
                    environment.tuple(
                        actual.key().clone(),
                        vec![Value::Boolean(a), Value::Boolean(b)],
                        bounds,
                        storage,
                    )
                })
                .expect("genuine tuple value")
            })
            .collect(),
        AdmittedCompositeForm::Record => pairs
            .into_iter()
            .flat_map(|(a, b)| [false, true].into_iter().map(move |flag| (a, b, flag)))
            .map(|(a, b, flag)| {
                let pair = with_owners(|bounds, storage| {
                    environment.tuple(
                        declaration(context, "Pair").key().clone(),
                        vec![Value::Boolean(a), Value::Boolean(b)],
                        bounds,
                        storage,
                    )
                })
                .expect("nested tuple");
                with_owners(|bounds, storage| {
                    environment.record(
                        actual.key().clone(),
                        vec![
                            ("flag", FieldValue::Present(Value::Boolean(flag))),
                            ("pair", FieldValue::Present(pair)),
                        ],
                        bounds,
                        storage,
                    )
                })
                .expect("genuine record value")
            })
            .collect(),
    }
}
fn with_owners<T>(run: impl FnOnce(&Bounds, &StorageBudget) -> T) -> T {
    let bounds = Bounds::new(LIMITS, Cancel::new());
    let storage = StorageBudget::new(StorageClass::Workspace, u64::MAX);
    run(&bounds, &storage)
}

#[trace("FR-018-AC-2", "FR-018-AC-8", "FR-018-AC-9", "TC-029")]
#[test]
fn genuine_nested_composites_match_outcomes_and_nominal_identity() {
    let (compiled, _) = compilation();
    let (environment, index) = environment(compiled.context());
    let cases: [(&str, Constructor, Oracle, EqualityOperator); 6] = [
        (
            "Pair",
            generated::environment_pair_same,
            generated::oracle_pair_same,
            EqualityOperator::Equal,
        ),
        (
            "Pair",
            generated::environment_pair_different,
            generated::oracle_pair_different,
            EqualityOperator::NotEqual,
        ),
        (
            "Holder",
            generated::environment_holder_same,
            generated::oracle_holder_same,
            EqualityOperator::Equal,
        ),
        (
            "Holder",
            generated::environment_holder_different,
            generated::oracle_holder_different,
            EqualityOperator::NotEqual,
        ),
        (
            "OtherPair",
            generated::environment_other_pair_same,
            generated::oracle_other_pair_same,
            EqualityOperator::Equal,
        ),
        (
            "OtherHolder",
            generated::environment_other_holder_same,
            generated::oracle_other_holder_same,
            EqualityOperator::Equal,
        ),
    ];
    for (name, constructor, oracle, operator) in cases {
        let prepared =
            with_owners(|bounds, storage| constructor(Some(compiled.context()), bounds, storage))
                .expect("actual emitted preparation");
        let shape = || ValueType::Composite(declaration(compiled.context(), name).key().clone());
        with_owners(|bounds, storage| environment.try_check_type(&shape(), bounds, storage))
            .expect("independent type check");
        let wire_node = declaration(compiled.context(), name).node();
        assert_eq!(wire_node, declaration(compiled.context(), name).key());
        let checked = with_owners(|bounds, storage| {
            environment.check_equality(
                operator,
                EqualityOperand::typed(shape()),
                EqualityOperand::typed(shape()),
                &index,
                bounds,
                storage,
            )
        })
        .expect("independent equality check");
        for left in values(&environment, compiled.context(), name) {
            for right in values(&environment, compiled.context(), name) {
                let direct = with_owners(|bounds, storage| {
                    checked.evaluate(&environment, &left, &right, bounds, storage)
                });
                let generated = with_owners(|bounds, storage| {
                    oracle(&prepared, &left, &right, bounds, storage)
                });
                assert_eq!(generated, direct, "{name}: {left:?}/{right:?}");
            }
        }
        let foreign_name = if name.ends_with("Pair") {
            if name == "Pair" {
                "OtherPair"
            } else {
                "Pair"
            }
        } else if name == "Holder" {
            "OtherHolder"
        } else {
            "Holder"
        };
        let left = values(&environment, compiled.context(), name).remove(0);
        let wrong = values(&environment, compiled.context(), foreign_name).remove(0);
        let actual =
            with_owners(|bounds, storage| oracle(&prepared, &left, &wrong, bounds, storage));
        let direct = with_owners(|bounds, storage| {
            checked.evaluate(&environment, &left, &wrong, bounds, storage)
        });
        assert_eq!(actual, direct, "same shape is not nominal identity");
        assert!(matches!(
            actual,
            Outcome::Stopped(filament_exact::Stop::Semantic(
                filament_exact::SemanticStop::Refused(_)
            ))
        ));
    }
}
