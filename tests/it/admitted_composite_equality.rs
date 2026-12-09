// SPDX-License-Identifier: AGPL-3.0-or-later
//! Authentic source-backed record/tuple generation and native owner agreement.
use super::admitted_composite_fixture as fixture;
use super::admitted_enum_equality::{
    checked, direct_source_item, generate_items, generate_items_with_libraries,
};
use filament_contract_codegen::{
    ClaimDisposition, CompositeEqualityLimits, CompositeEqualityRefusal, EqualityOperatorKind,
    OracleGenerationError,
};
use ix_trace_rs::trace;

fn foreign_context() -> fsl_replay::EmittedUnit<fsl_replay::AdmittedContext> {
    fsl_replay::compile_admitted(fsl_replay::CompileRequest::new(
        fsl_replay::CompileUnit {
            source: fsl_replay::SourceIdentity::new("test", "foreign-composites.native"),
            package_name: "foreign-composites".to_owned(),
            path: "foreign-composites.native",
            bytes: fixture::SOURCE.as_bytes(),
        },
        &crate::empty_model_packages(),
        &fsl_replay::DependencyInput::default(),
        fsl_replay::StageLimits::default(),
        fsl_replay::ReplayLimits::default(),
    ))
    .expect("independent foreign source compiles")
}

const FUNCTIONS: [&str; 6] = [
    "pair_same",
    "pair_different",
    "holder_same",
    "holder_different",
    "other_pair_same",
    "other_holder_same",
];

#[trace(
    "FR-018-AC-2",
    "FR-018-AC-8",
    "FR-018-AC-9",
    "FR-018-AC-39",
    "FR-018-AC-42",
    "TC-029"
)]
#[test]
fn genuine_record_tuple_closure_and_native_oracles_use_original_owner_keys() {
    for (mode, transitive) in [("direct", false), ("transitive", true)] {
        let (compiled, libraries) = fixture::imported(transitive);
        let package = checked(&compiled, &libraries);
        let items = FUNCTIONS
            .iter()
            .map(|name| {
                let mut item = direct_source_item(&package, name);
                if name.ends_with("different") {
                    item.operator = EqualityOperatorKind::NotEqual;
                }
                item
            })
            .collect::<Vec<_>>();
        let generated = generate_items_with_libraries(
            &package,
            Some(compiled.context()),
            &items,
            &[],
            Default::default(),
            &libraries,
        )
        .expect("real complete composite closure");
        assert_eq!(generated.claim_map.items.len(), FUNCTIONS.len());
        let mut names = String::new();
        for (name, item) in FUNCTIONS.iter().zip(&items) {
            let claim = generated
                .claim_map
                .items
                .iter()
                .find(|claim| claim.node_id == item.node_id)
                .expect("actual function claim");
            let ClaimDisposition::Generated(claim) = &claim.result else {
                panic!("genuine composite refused: {:?}", claim.result)
            };
            names.push_str(&format!(
                "pub use self::{{{} as environment_{name}, {} as oracle_{name}}};\n",
                claim.environment_symbol, claim.oracle_symbol
            ));
        }
        for artifact in &generated.artifacts {
            if artifact.path.ends_with(".rs") {
                assert!(
                    !artifact.contents.contains("NodeKey::from_"),
                    "emitted keys must come from owner context"
                );
            }
        }
        let reverse = items.iter().rev().cloned().collect::<Vec<_>>();
        assert_eq!(
            generated,
            generate_items_with_libraries(
                &package,
                Some(compiled.context()),
                &reverse,
                &[],
                Default::default(),
                &libraries
            )
            .expect("same canonical request")
        );
        super::exact_scalar_agreement::run_agreement_cases(
            &format!("admitted-composite-equality-{mode}"),
            generated
                .artifacts
                .iter()
                .map(|artifact| (artifact.path.as_str(), artifact.contents.as_str())),
            &[("names.rs", names.as_str()), ("context-mode", mode)],
            "tests/admitted_composite_support/agreement_cases.rs",
        );
        let selected = &items[0];
        let absent = generate_items_with_libraries(
            &package,
            None,
            std::slice::from_ref(selected),
            &[],
            Default::default(),
            &libraries,
        )
        .expect("typed missing capability");
        assert!(
            matches!(&absent.claim_map.items[0].result, ClaimDisposition::Refused {
            refusal: CompositeEqualityRefusal::MissingAdmittedContext { type_node_id }
        } if type_node_id == &selected.left.source_type)
        );
        let exhausted = generate_items_with_libraries(
            &package,
            None,
            std::slice::from_ref(selected),
            &[],
            CompositeEqualityLimits {
                type_resolution_work_units: 0,
                ..Default::default()
            },
            &libraries,
        )
        .expect("work refusal before capability lookup");
        assert!(matches!(
            &exhausted.claim_map.items[0].result,
            ClaimDisposition::Refused {
                refusal: CompositeEqualityRefusal::TypeResolutionWorkExhausted {
                    limit: 0,
                    consumed: 1
                }
            }
        ));
        let other = foreign_context();
        assert_ne!(
            other.context().package_name(),
            compiled.context().package_name()
        );
        for requested in [Vec::new(), vec![selected.clone()]] {
            assert!(matches!(
                generate_items_with_libraries(
                    &package,
                    Some(other.context()),
                    &requested,
                    &[],
                    Default::default(),
                    &libraries
                ),
                Err(OracleGenerationError::ContextPackageMismatch { .. })
            ));
        }
    }
}

#[trace("FR-018-AC-10", "FR-018-AC-11", "TC-029")]
#[test]
fn same_shaped_record_and_tuple_names_keep_distinct_repeatable_owner_identities() {
    let dependencies = fsl_replay::DependencyInput::default();
    let compiled = fixture::compile(fixture::SOURCE, &dependencies);
    let fresh = fixture::compile(fixture::SOURCE, &dependencies);
    let declarations = compiled.context().composites().collect::<Vec<_>>();
    assert_eq!(declarations.len(), 4);
    let keys = declarations
        .iter()
        .map(|item| item.key())
        .collect::<std::collections::BTreeSet<_>>();
    assert_eq!(keys.len(), 4, "same-shaped declarations are not aliases");
    for actual in declarations {
        let wire = actual.node();
        assert_eq!(
            compiled
                .context()
                .composite_declaration(wire)
                .expect("repeat lookup"),
            actual
        );
        assert_eq!(
            fresh
                .context()
                .composite_declaration(wire)
                .expect("same real source"),
            actual
        );
    }
}

/// Retain source, complete package and capability together; no expressions are appended or rekeyed.
pub(super) fn assert_authentic_recursive_item_generation() {
    let source = concat!(
        "language \"ix:native\" edition \"1-draft\";\nprofile v = \"filament.value.complete/v1\";\n",
        "record List { next: List?; }\nrecord Tree { kids: Sequence<Tree>[0, 3]; }\n",
        "function list_same using v(a: List,b: List): Boolean pure { a = b }\n",
        "function tree_same using v(a: Tree,b: Tree): Boolean pure { a = b }\n",
    );
    let compiled = fixture::compile(source, &fsl_replay::DependencyInput::default());
    let package = checked(&compiled, &[]);
    let batch = ["list_same", "tree_same"].map(|function| direct_source_item(&package, function));
    let both = generate_items(&package, Some(compiled.context()), &batch, &[])
        .expect("both original recursive equalities lower together");
    assert_eq!(both.claim_map.items.len(), 2);
    assert!(both
        .claim_map
        .items
        .iter()
        .all(|claim| matches!(claim.result, ClaimDisposition::Generated(_))));
    let batch_source = &both
        .artifacts
        .iter()
        .find(|artifact| artifact.path == "src/lib.rs")
        .unwrap()
        .contents;
    assert_eq!(batch_source.matches("pub fn oracle_").count(), 2);
    assert_eq!(batch_source.matches("pub fn environment_").count(), 2);
    for (function, name, field, optional) in [
        ("list_same", "List", "next", true),
        ("tree_same", "Tree", "kids", false),
    ] {
        let item = direct_source_item(&package, function);
        let actual = compiled
            .context()
            .composites()
            .find(|declaration| {
                declaration
                    .qualified_name()
                    .iter()
                    .map(|part| part.as_str())
                    .eq([name])
            })
            .expect("genuine recursive source declaration");
        assert_eq!(actual.form(), fsl_replay::AdmittedCompositeForm::Record);
        assert_eq!(
            actual.node().to_string(),
            compiled
                .context()
                .wire_graph()
                .key(&item.left.source_type)
                .expect("source type belongs to admitted graph")
                .to_string()
        );
        assert_eq!(item.left.source_type, item.right.source_type);
        let output = generate_items(
            &package,
            Some(compiled.context()),
            std::slice::from_ref(&item),
            &[],
        )
        .expect("actual source and original capability lower together");
        assert_eq!(output.claim_map.items.len(), 1);
        let ClaimDisposition::Generated(claim) = &output.claim_map.items[0].result else {
            panic!(
                "authentic recursive item refused: {:?}",
                output.claim_map.items[0].result
            )
        };
        assert_eq!(claim.declaration_keys, vec![item.left.source_type.clone()]);
        assert_eq!(
            claim.declaration_runtime_keys,
            vec![actual.key().to_string()]
        );
        let lib = &output
            .artifacts
            .iter()
            .find(|artifact| artifact.path == "src/lib.rs")
            .expect("emitted library")
            .contents;
        assert_eq!(lib.matches("pub fn oracle_").count(), 1);
        assert_eq!(lib.matches("pub fn environment_").count(), 1);
        assert!(lib.contains(&claim.oracle_symbol));
        let recipe = "lookup_composite_key(_context, ";
        assert!(lib.contains(&format!("sv::CompositeDeclaration::new({recipe}")));
        assert!(lib.contains(&format!(
            "&[{name:?}], fsl_replay::AdmittedCompositeForm::Record)?"
        )));
        assert!(lib.contains(&format!("sv::FieldDeclaration::new({field:?}, {{")));
        assert!(lib.contains("exact::ValueType::Composite(lookup_composite_key(_context, "));
        let presence = if optional {
            "exact::Presence::Optional)"
        } else {
            "exact::Presence::Required)"
        };
        assert!(lib.contains(presence));
        if !optional {
            assert!(lib.contains("exact::CollectionKind::Sequence"));
            assert!(lib.contains("rebuild_cardinality(0, 3)?"));
        }
        assert!(!lib.contains("NodeKey::from_"));
    }
}

#[trace("FR-018-AC-2", "FR-018-AC-8", "FR-018-AC-39", "FR-018-AC-42", "TC-029")]
#[test]
fn genuine_composite_host_generation_preserves_closure_and_capability_ordering() {
    for transitive in [false, true] {
        let (compiled, libraries) = fixture::imported(transitive);
        let package = checked(&compiled, &libraries);
        let items = FUNCTIONS
            .iter()
            .map(|name| {
                let mut item = direct_source_item(&package, name);
                if name.ends_with("different") {
                    item.operator = EqualityOperatorKind::NotEqual;
                }
                item
            })
            .collect::<Vec<_>>();
        let generated = generate_items_with_libraries(
            &package,
            Some(compiled.context()),
            &items,
            &[],
            Default::default(),
            &libraries,
        )
        .expect("real complete composite closure");
        assert_eq!(generated.claim_map.items.len(), FUNCTIONS.len());
        for claim in &generated.claim_map.items {
            assert!(
                matches!(claim.result, ClaimDisposition::Generated(_)),
                "genuine closure refused: {:?}",
                claim.result
            );
        }
        for artifact in &generated.artifacts {
            if artifact.path.ends_with(".rs") {
                assert!(
                    !artifact.contents.contains("NodeKey::from_"),
                    "emitted keys must come from owner context"
                );
            }
        }
        let reverse = items.iter().rev().cloned().collect::<Vec<_>>();
        assert_eq!(
            generated,
            generate_items_with_libraries(
                &package,
                Some(compiled.context()),
                &reverse,
                &[],
                Default::default(),
                &libraries
            )
            .expect("same canonical request")
        );
        let selected = &items[0];
        let absent = generate_items_with_libraries(
            &package,
            None,
            std::slice::from_ref(selected),
            &[],
            Default::default(),
            &libraries,
        )
        .expect("typed missing capability");
        assert!(
            matches!(&absent.claim_map.items[0].result, ClaimDisposition::Refused {
            refusal: CompositeEqualityRefusal::MissingAdmittedContext { type_node_id }
        } if type_node_id == &selected.left.source_type)
        );
        let exhausted = generate_items_with_libraries(
            &package,
            None,
            std::slice::from_ref(selected),
            &[],
            CompositeEqualityLimits {
                type_resolution_work_units: 0,
                ..Default::default()
            },
            &libraries,
        )
        .expect("work refusal before capability lookup");
        assert!(matches!(
            &exhausted.claim_map.items[0].result,
            ClaimDisposition::Refused {
                refusal: CompositeEqualityRefusal::TypeResolutionWorkExhausted {
                    limit: 0,
                    consumed: 1
                }
            }
        ));
        let other = foreign_context();
        assert_ne!(
            other.context().package_name(),
            compiled.context().package_name()
        );
        for requested in [Vec::new(), vec![selected.clone()]] {
            assert!(matches!(
                generate_items_with_libraries(
                    &package,
                    Some(other.context()),
                    &requested,
                    &[],
                    Default::default(),
                    &libraries
                ),
                Err(OracleGenerationError::ContextPackageMismatch { .. })
            ));
        }
    }
}

#[trace("TC-029", "FR-018-AC-44")]
#[test]
fn genuine_union_host_generation_closes_nested_owner_declarations() {
    let compiled = fixture::compile(
        fixture::UNION_SOURCE,
        &fsl_replay::DependencyInput::default(),
    );
    let package = checked(&compiled, &[]);
    let items = ["shape_same", "other_same", "wrap_same", "healthy"]
        .map(|name| direct_source_item(&package, name));
    let generated = generate_items(&package, Some(compiled.context()), &items, &[])
        .expect("genuine union batch");
    for (item, names) in items.iter().zip([
        vec!["Payload", "Shape"],
        vec!["Payload", "Other"],
        vec!["Payload", "Shape", "Other", "Wrap"],
        vec![],
    ]) {
        let claim = generated
            .claim_map
            .items
            .iter()
            .find(|claim| claim.node_id == item.node_id)
            .expect("one disposition per requested equality");
        let ClaimDisposition::Generated(claim) = &claim.result else {
            panic!("genuine union equality must generate: {:?}", claim.result);
        };
        let expected = names
            .into_iter()
            .map(|name| {
                let owner = compiled
                    .context()
                    .composites()
                    .find(|owner| {
                        owner
                            .qualified_name()
                            .iter()
                            .map(|part| part.as_str())
                            .eq([name])
                    })
                    .expect("original source declaration");
                (owner.node().clone(), owner.key().to_string())
            })
            .collect::<std::collections::BTreeMap<_, _>>();
        assert_eq!(
            claim.declaration_keys.len(),
            claim.declaration_runtime_keys.len()
        );
        let actual = claim
            .declaration_keys
            .iter()
            .zip(&claim.declaration_runtime_keys)
            .map(|(node, key)| {
                (
                    compiled
                        .context()
                        .wire_graph()
                        .key(node)
                        .expect("declaration belongs to admitted graph"),
                    key.clone(),
                )
            })
            .collect::<std::collections::BTreeMap<_, _>>();
        assert_eq!(
            actual, expected,
            "returned nested declaration closure uses owner wire nodes and type handles"
        );
    }
}

#[trace("TC-029", "FR-018-AC-44")]
#[test]
fn genuine_union_capability_refusals_preserve_the_healthy_sibling() {
    let compiled = fixture::compile(fixture::UNION_SOURCE, &Default::default());
    let package = checked(&compiled, &[]);
    let union = direct_source_item(&package, "wrap_same");
    let healthy = direct_source_item(&package, "healthy");
    let batch = [union.clone(), healthy.clone()];
    let alone = generate_items(&package, None, std::slice::from_ref(&healthy), &[]).unwrap();
    let absent = generate_items(&package, None, &batch, &[]).unwrap();
    let code = |output: &filament_contract_codegen::CompositeEqualityOracles| {
        output
            .artifacts
            .iter()
            .filter(|artifact| artifact.path != "claim-map.json")
            .cloned()
            .collect::<Vec<_>>()
    };
    assert_eq!(
        code(&absent),
        code(&alone),
        "failed Union emits no symbols and preserves sibling bytes"
    );
    let refused = absent
        .claim_map
        .items
        .iter()
        .find(|claim| claim.node_id == union.node_id)
        .unwrap();
    assert!(matches!(&refused.result, ClaimDisposition::Refused {
        refusal: CompositeEqualityRefusal::MissingAdmittedContext { type_node_id }
    } if type_node_id == &union.left.source_type));
    let other = fixture::compile(fixture::SOURCE, &Default::default());
    assert!(matches!(
        generate_items(&package, Some(other.context()), &batch, &[]),
        Err(OracleGenerationError::ContextPackageContentMismatch)
    ));
    let limited = super::admitted_enum_equality::generate_items_with_limits(
        &package,
        None,
        &batch,
        &[],
        CompositeEqualityLimits {
            type_resolution_work_units: 2,
            ..Default::default()
        },
    )
    .unwrap();
    // Absence is discovered at the root before any child work is charged.
    assert_eq!(code(&limited), code(&alone));
    let exhausted = super::admitted_enum_equality::generate_items_with_limits(
        &package,
        Some(compiled.context()),
        &batch,
        &[],
        CompositeEqualityLimits {
            type_resolution_work_units: 2,
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(code(&exhausted), code(&alone));
    let refused = exhausted
        .claim_map
        .items
        .iter()
        .find(|claim| claim.node_id == union.node_id)
        .unwrap();
    assert!(matches!(
        &refused.result,
        ClaimDisposition::Refused {
            refusal: CompositeEqualityRefusal::TypeResolutionWorkExhausted {
                limit: 2,
                consumed: 3
            }
        }
    ));
    let complete = generate_items(&package, Some(compiled.context()), &batch, &[]).unwrap();
    let reversed =
        generate_items(&package, Some(compiled.context()), &[healthy, union], &[]).unwrap();
    assert_eq!(complete, reversed);
    let lib = &complete
        .artifacts
        .iter()
        .find(|artifact| artifact.path == "src/lib.rs")
        .unwrap()
        .contents;
    syn::parse_file(lib).expect("emitted Union preparation is valid Rust syntax");
    assert!(lib.contains("environment.seal_union_verified(key, declaration.node().clone(), members.iter().map(|member| member.member().clone()).collect())"));
    assert!(
        lib.contains("lookup_composite_key(_context,")
            && lib.contains("fsl_replay::AdmittedCompositeForm::Union")
    );
    assert!(!lib.contains("NodeKey::from_"));
}

#[trace("FR-018-AC-39", "FR-018-AC-42", "TC-029")]
#[test]
fn reader_refuses_a_package_without_its_checked_term_sidecar() {
    use filament_contract_model::{
        encode_checked_package_v2, CheckedPackageEvidence, CheckedPackageReadLimits,
        CheckedPackageRefusalCause, CheckedPackageRefusalCode, CheckedPackageSidecarsRef,
        CheckedPackageSourceCorrespondenceRef, CheckedPackageV2, CheckedPackageV2ReadResult,
    };
    let compiled = fixture::compile(fixture::UNION_SOURCE, &Default::default());
    let original = checked(&compiled, &[]);
    assert!(original.checked_term_data().is_some());
    let item = direct_source_item(&original, "healthy");
    generate_items(
        &original,
        Some(compiled.context()),
        std::slice::from_ref(&item),
        &[],
    )
    .expect("unchanged complete source matches its context");
    let bytes = encode_checked_package_v2(
        original.name(),
        original.lock(),
        &original.graph().to_owned_wire(),
        CheckedPackageSourceCorrespondenceRef {
            source_map: original.source_map(),
            refinement_step_rows: original.refinement_step_rows(),
        },
        CheckedPackageSidecarsRef {
            checked_term_data: None,
            claim_names: original.claim_names(),
            temporal_bindings: original.temporal_bindings(),
            temporal_clause_names: original.temporal_clause_names(),
            schedulability_claims: original.schedulability_claim_rows(),
            operation_effects: original.operation_effect_rows(),
            operation_bodies: original.operation_body_rows(),
        },
        original.capability_report(),
        original.diagnostics(),
        filament_canonical::Limits::new(u64::MAX),
    )
    .expect("encode a package without its checked-term sidecar");
    let mut evidence = CheckedPackageEvidence::new();
    evidence.support_feature("filament.value.complete/v1");
    // The reader refuses a package with function bodies and no checked-term sidecar, so the
    // absence never reaches the context comparison. FR-018-AC-39 and FR-018-AC-42 are silent on the
    // absent-sidecar case (spec gap noted on the PR).
    let CheckedPackageV2ReadResult::Refused(refusal) =
        CheckedPackageV2::read(&bytes, CheckedPackageReadLimits::bounded(), &evidence)
    else {
        panic!("a package without its checked-term sidecar must be refused by the reader");
    };
    assert_eq!(refusal.code, CheckedPackageRefusalCode::InvalidPackage);
    assert_eq!(
        refusal.cause,
        Some(CheckedPackageRefusalCause::InvalidValue)
    );
    assert_eq!(
        refusal.loci[0]
            .path
            .as_ref()
            .map(ToString::to_string)
            .as_deref(),
        Some("/checked_term_data/body_locations")
    );
}

#[trace("FR-018-AC-2", "FR-018-AC-8", "FR-018-AC-17", "TC-029")]
#[test]
fn genuine_union_reconstruction_compiles_and_prepares_typed_members() {
    let source = "language \"ix:native\" edition \"1-draft\";\nprofile v = \"filament.value.complete/v1\";\nunion Shape { Empty, Flag(Boolean) }\nfunction f using v(a: Shape,b: Shape): Boolean pure { a = b }\n";
    let compiled = fsl_replay::compile_admitted(fsl_replay::CompileRequest::new(
        fsl_replay::CompileUnit {
            source: fsl_replay::SourceIdentity::new("test", "union.native"),
            package_name: "union-identifier".to_owned(),
            path: "union.native",
            bytes: source.as_bytes(),
        },
        &crate::empty_model_packages(),
        &fsl_replay::DependencyInput::default(),
        fsl_replay::StageLimits::default(),
        fsl_replay::ReplayLimits::default(),
    ))
    .expect("genuine union source");
    let package = checked(&compiled, &[]);
    let item = super::admitted_enum_equality::direct_source_item(&package, "f");
    let generated = generate_items(&package, Some(compiled.context()), &[item], &[])
        .expect("genuine union generation");
    let ClaimDisposition::Generated(claim) = &generated.claim_map.items[0].result else {
        panic!("genuine union refused");
    };
    let names = format!(
        "pub use self::{{{} as environment_shape, {} as oracle_shape}};\n",
        claim.environment_symbol, claim.oracle_symbol
    );
    super::exact_scalar_agreement::run_agreement_cases(
        "admitted-union-identifier",
        generated
            .artifacts
            .iter()
            .map(|artifact| (artifact.path.as_str(), artifact.contents.as_str())),
        &[("names.rs", &names), ("original.native", source)],
        "tests/admitted_composite_support/union_identifier.rs",
    );
}
