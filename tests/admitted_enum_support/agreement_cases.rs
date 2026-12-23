//! Actual generated enum oracles versus direct FSV, both using real admitted identities.
#[path = "fixture.rs"]
mod fixture;
#[path = "native_values.rs"]
mod native_values;
mod generated {
    // Include the exact emitted SUT, preserving its private prepared fields for private controls.
    include!(concat!(env!("CARGO_MANIFEST_DIR"), "/src/lib.rs"));
    include!(concat!(env!("CARGO_MANIFEST_DIR"), "/names.rs"));

    fn wire(key: &exact::NodeKey) -> filament_contract_model::CheckedNodeId {
        filament_contract_model::CheckedNodeId {
            package: key.package().into(),
            path: key
                .path()
                .into_iter()
                .map(|segment| match segment {
                    exact::PathSegment::Text(name) => {
                        filament_contract_model::CheckedNodePathSegment::Name(name.into())
                    }
                    exact::PathSegment::Node(child) => {
                        filament_contract_model::CheckedNodePathSegment::Node(std::sync::Arc::new(
                            wire(&child),
                        ))
                    }
                })
                .collect(),
            ordinal: key.ordinal(),
        }
    }

    #[ix_trace_rs::trace("FR-018-AC-35", "TC-029")]
    #[test]
    fn emitted_lookup_retains_direct_or_transitive_original_foreign_package() {
        let (compiled, libraries) = super::native_values::native_compilation();
        let prepared = environment_ordered_same(Some(compiled.context()))
            .expect("same original package bound first");
        let shades = libraries
            .iter()
            .find(|(identity, _)| identity == "test/shades")
            .expect("original shade package");
        let shade = shades
            .1
            .context()
            .enums()
            .next()
            .expect("genuine foreign enum");
        let key = shade.key().clone();
        let expected = shades.1.context().package_name().clone();
        let mut members = prepared.enum_members.clone();
        let result = rebuild_enum(
            prepared.context,
            &mut members,
            wire(&key),
            &["Shade"],
            false,
        );
        assert!(
            matches!(result, Err(EnvironmentError::Lookup(fsl_replay::AdmittedLookupRefusal::Foreign {
            declaration, package,
        })) if declaration == key && package == expected)
        );
        let result = lookup_enum_case(
            prepared.context,
            &wire(&key),
            &exact::Identifier::new("DARK").expect("identifier"),
        );
        assert!(
            matches!(result, Err(EnvironmentError::Lookup(fsl_replay::AdmittedLookupRefusal::Foreign {
            declaration, package,
        })) if declaration == key && package == expected)
        );
    }

    /// Private preparation components retain the real lookup fields, without forging a context.
    #[ix_trace_rs::trace("FR-018-AC-35", "TC-029")]
    #[test]
    fn emitted_lookup_components_preserve_unknown_declaration_and_case() {
        let (compiled, _) = super::native_values::native_compilation();
        let prepared =
            environment_ordered_same(Some(compiled.context())).expect("genuine prepared");
        let unknown = exact::NodeKey::new(
            "unknown",
            vec![exact::PathSegment::Text("absent".to_owned())],
            0,
        )
        .expect("structural negative key");
        assert!(
            matches!(prepared.context.expect("genuine retained capability").enum_declaration(&unknown),
            Err(fsl_replay::AdmittedLookupRefusal::Unknown { declaration, case: None }) if declaration == unknown)
        );
        let mut members = prepared.enum_members.clone();
        let result = rebuild_enum(
            prepared.context,
            &mut members,
            wire(&unknown),
            &["Ordered"],
            true,
        );
        assert!(
            matches!(result, Err(EnvironmentError::Lookup(fsl_replay::AdmittedLookupRefusal::Unknown {
            declaration, case: None,
        })) if declaration == unknown)
        );
        let ordered = prepared
            .context
            .expect("genuine retained capability")
            .enums()
            .find(|item| {
                item.qualified_name()
                    .iter()
                    .map(|part| part.as_str())
                    .eq(["Ordered"])
            })
            .expect("real ordered enum");
        let key = ordered.key().clone();
        let absent = exact::Identifier::new("ABSENT").expect("identifier");
        let result = lookup_enum_case(prepared.context, &wire(&key), &absent);
        assert!(
            matches!(result, Err(EnvironmentError::Lookup(fsl_replay::AdmittedLookupRefusal::Unknown {
            declaration, case: Some(case),
        })) if declaration == key && case == absent)
        );
    }

    #[ix_trace_rs::trace("FR-018-AC-39", "FR-018-AC-42", "TC-029")]
    #[test]
    fn nominal_absence_and_private_binding_faults_refuse_before_evaluation() {
        let (compiled, _) = super::native_values::native_compilation();
        let ordered = compiled
            .context()
            .enums()
            .find(|item| {
                item.qualified_name()
                    .iter()
                    .map(|part| part.as_str())
                    .eq(["Ordered"])
            })
            .expect("actual nominal declaration");
        let expected = ordered.key().clone();
        assert!(matches!(environment_ordered_same(None),
            Err(EnvironmentError::MissingAdmittedContext { declaration }) if declaration == wire(&expected)));
        let values = super::native_values::enum_data(compiled.context(), "Ordered");
        let other = super::fixture::compile(&format!(
            "{}enum Extra {{ X, Y }}\n",
            super::fixture::SOURCE
        ));
        assert_eq!(
            other.context().package_name(),
            compiled.context().package_name()
        );
        assert_ne!(
            other.context().package_bytes(),
            compiled.context().package_bytes()
        );
        for fault in ["absent", "wrong-present", "item", "package", "recipe"] {
            let mut prepared =
                environment_ordered_same(Some(compiled.context())).expect("genuine preparation");
            match fault {
                "absent" => prepared.context = None,
                "wrong-present" => prepared.context = Some(other.context()),
                "item" => prepared.binding = "wrong-item",
                "package" => prepared.expected_name = "wrong-package",
                "recipe" => prepared.requires_context = false,
                _ => panic!("finite test fixture"),
            }
            let result = super::with_owners(|bounds, storage| {
                oracle_ordered_same(
                    &prepared,
                    &values.values[0],
                    &values.values[0],
                    bounds,
                    storage,
                )
            });
            assert_eq!(
                result,
                filament_exact::Outcome::Stopped(filament_exact::Stop::Semantic(filament_exact::SemanticStop::Refused(filament_exact::Refusal::CheckedInvariant {
                    cause:
                        filament_exact::CheckedInvariantCause::GeneratedDescriptorReconstructionFailed,
                }))),
                "{fault}"
            );
        }
    }
}
use filament_exact::{
    Bounds, Cancel, CheckedInvariantCause, Outcome, Refusal, StorageBudget, StorageClass,
    ValueLimits,
};
use filament_semantic_value::declaration::{EqualityOperand, EqualityOperator, TypeEnvironment};
use ix_trace_rs::trace;

type Constructor = for<'ctx> fn(
    Option<&'ctx fsl_replay::AdmittedContext>,
) -> Result<
    generated::PreparedEqualityEnvironment<'ctx>,
    generated::EnvironmentError,
>;
type Oracle = fn(
    &generated::PreparedEqualityEnvironment<'_>,
    &filament_exact::Value,
    &filament_exact::Value,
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

fn with_owners<T>(run: impl FnOnce(&Bounds, &StorageBudget) -> T) -> T {
    let bounds = Bounds::new(LIMITS, Cancel::new());
    let storage = StorageBudget::new(StorageClass::Workspace, u64::MAX);
    run(&bounds, &storage)
}

#[trace("FR-018-AC-34", "FR-018-AC-36", "TC-029")]
#[test]
fn complete_genuine_enum_pairs_match_outcomes_under_shared_bounds_and_storage() {
    let (compiled, _) = native_values::native_compilation();
    assert!(!fixture::SOURCE.contains("::"));
    let cases: [(&str, Constructor, Oracle, EqualityOperator); 4] = [
        (
            "Ordered",
            generated::environment_ordered_same,
            generated::oracle_ordered_same,
            EqualityOperator::Equal,
        ),
        (
            "Ordered",
            generated::environment_ordered_different,
            generated::oracle_ordered_different,
            EqualityOperator::NotEqual,
        ),
        (
            "Unordered",
            generated::environment_unordered_same,
            generated::oracle_unordered_same,
            EqualityOperator::Equal,
        ),
        (
            "Other",
            generated::environment_other_same,
            generated::oracle_other_same,
            EqualityOperator::Equal,
        ),
    ];
    for (name, construct, oracle, operator) in cases {
        let data = native_values::enum_data(compiled.context(), name);
        assert!(data.names.iter().any(|case| case == "UNUSED"));
        let expected_names = if name == "Unordered" {
            ["DONE", "READY", "UNUSED"]
        } else {
            ["READY", "DONE", "UNUSED"]
        };
        assert_eq!(data.names, expected_names);
        let prepared = construct(Some(compiled.context())).expect("real prepared environment");
        let environment = TypeEnvironment::default();
        let checked = environment
            .check_equality(
                operator,
                EqualityOperand::typed(data.shape.clone()),
                EqualityOperand::typed(data.shape.clone()),
                &data.index,
            )
            .expect("real owner equality");
        for left in &data.values {
            for right in &data.values {
                let direct = with_owners(|bounds, storage| {
                    checked.evaluate(&environment, left, right, bounds, storage)
                });
                let actual =
                    with_owners(|bounds, storage| oracle(&prepared, left, right, bounds, storage));
                assert!(matches!(actual, Outcome::Completed(_)));
                assert_eq!(actual, direct);
            }
        }
    }
}

#[trace("FR-018-AC-34", "FR-018-AC-36", "TC-029")]
#[test]
fn same_case_of_distinct_genuine_declarations_is_not_an_alias() {
    let (compiled, _) = native_values::native_compilation();
    let ordered = native_values::enum_data(compiled.context(), "Ordered");
    let other = native_values::enum_data(compiled.context(), "Other");
    assert_eq!(ordered.names, other.names);
    for (left, right) in ordered.members.iter().zip(&other.members) {
        assert_ne!(left.variant(), right.variant());
        let refused = with_owners(|bounds, storage| {
            filament_semantic_value::enumeration::compare_enum(
                filament_exact::ComparisonOperator::Equal,
                left,
                right,
                bounds,
                storage,
            )
        });
        assert!(matches!(
            refused,
            Err(filament_exact::IllTyped {
                cause: filament_exact::IllTypedCause::DistinctEnumDeclarations
            })
        ));
    }
    let prepared =
        generated::environment_ordered_same(Some(compiled.context())).expect("ordered prepared");
    let result = with_owners(|bounds, storage| {
        generated::oracle_ordered_same(
            &prepared,
            &ordered.values[0],
            &other.values[0],
            bounds,
            storage,
        )
    });
    assert_eq!(
        result,
        Outcome::Stopped(filament_exact::Stop::Semantic(filament_exact::SemanticStop::Refused(Refusal::CheckedInvariant {
            cause: CheckedInvariantCause::EqualityOperandSourceNotAdmitted
        })))
    );
}

#[trace("FR-018-AC-33", "FR-018-AC-36", "TC-029")]
#[test]
fn wrong_original_package_and_wrong_prepared_item_refuse_before_evaluation() {
    let (compiled, _) = native_values::native_compilation();
    let changed = fixture::compile(&format!("{}enum Extra {{ X, Y }}\n", fixture::SOURCE));
    assert_eq!(
        compiled.context().package_name(),
        changed.context().package_name()
    );
    assert_ne!(
        compiled.context().package_bytes(),
        changed.context().package_bytes()
    );
    assert!(matches!(
        generated::environment_ordered_same(Some(changed.context())),
        Err(generated::EnvironmentError::ContextPackageContentMismatch)
    ));
    let prepared =
        generated::environment_ordered_same(Some(compiled.context())).expect("real prepared");
    let data = native_values::enum_data(compiled.context(), "Unordered");
    let result = with_owners(|bounds, storage| {
        generated::oracle_unordered_same(
            &prepared,
            &data.values[0],
            &data.values[0],
            bounds,
            storage,
        )
    });
    assert_eq!(
        result,
        Outcome::Stopped(filament_exact::Stop::Semantic(filament_exact::SemanticStop::Refused(Refusal::CheckedInvariant {
            cause: CheckedInvariantCause::GeneratedDescriptorReconstructionFailed
        })))
    );
}
