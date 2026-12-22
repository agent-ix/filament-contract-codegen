//! Host controls for the actual generator's admitted Union closure and seals.

use super::*;
use admitted::composite_fixture as fixture;
use filament_contract_model::{
    CheckedPackageEvidence, CheckedPackageReadLimits, CheckedPackageV2, CheckedPackageV2ReadResult,
};
use ix_trace_rs::trace;

fn compilation() -> (
    CheckedPackageV2,
    fsl_replay_spine::admitted::AdmittedContext,
) {
    let compiled = fixture::compile(fixture::UNION_SOURCE, &Default::default());
    let mut evidence = CheckedPackageEvidence::new();
    evidence.support_feature("filament.value.complete/v1");
    let read = CheckedPackageV2::read(
        compiled.package().bytes(),
        CheckedPackageReadLimits::bounded(),
        &evidence,
    );
    let CheckedPackageV2ReadResult::Admitted(package) = read else {
        panic!("authentic source must pass the strict reader: {read:?}");
    };
    (*package, compiled.into_parts().1)
}

fn declaration<'a>(
    context: &'a fsl_replay_spine::admitted::AdmittedContext,
    name: &str,
) -> &'a fsl_replay_spine::admitted::AdmittedComposite {
    context
        .composites()
        .find(|item| {
            item.qualified_name()
                .iter()
                .map(|part| part.as_str())
                .eq([name])
        })
        .expect("original declaration")
}

fn closure<'ctx>(
    package: &CheckedPackageV2,
    context: &'ctx fsl_replay_spine::admitted::AdmittedContext,
    bounds: &exact::Bounds,
    storage: &exact::StorageBudget,
) -> Result<TypeClosure<'ctx>, crate::oracle::checked_graph::CheckedGraphError> {
    let graph = Graph::from_checked(package, bounds, storage)?;
    let root = declaration(context, "Wrap");
    let id = package
        .resolved_graph()
        .nodes
        .iter()
        .find(|node| {
            fsl_package::wire_id::structural_key(&node.node_id, bounds, storage)
                .ok()
                .as_ref()
                == Some(root.node())
        })
        .expect("original Union node")
        .node_id
        .clone();
    let mut closure = TypeClosure::default();
    assert!(
        matches!(resolve_type(Some(context), &graph, &BTreeMap::new(), &mut closure, &id),
        Ok(ValueType::Composite(ref key)) if key == root.key())
    );
    Ok(closure)
}

fn environment(
    closure: &TypeClosure<'_>,
    bounds: &exact::Bounds,
    storage: &exact::StorageBudget,
) -> TypeEnvironment {
    match admit_environment(
        None,
        closure
            .composites
            .values()
            .map(|item| {
                item.checked_copy(&bounds, &storage)
                    .expect("bounded declaration copy")
            })
            .collect(),
        &closure.composite_bindings,
        &bounds,
        &storage,
    ) {
        Ok(environment) => environment,
        _ => panic!("authentic closure must admit and seal"),
    }
}

fn owners() -> (exact::Bounds, exact::StorageBudget) {
    (
        exact::Bounds::new(
            exact::ValueLimits {
                integer_bits: u64::MAX,
                decimal_digits: u64::MAX,
                scale_expansion: u64::MAX,
                text_input_bytes: u64::MAX,
                text_scalars: u64::MAX,
                normalized_scalars: u64::MAX,
                unit_edges: u64::MAX,
                value_occurrences: u64::MAX,
            },
            exact::Cancel::new(),
        ),
        exact::StorageBudget::new(exact::StorageClass::Retained, u64::MAX),
    )
}

#[trace("TC-029", "FR-018-AC-44")]
#[test]
fn union_closure_seals_owner_members_and_admits_each_nested_payload() {
    let (package, context) = compilation();
    let (bounds, storage) = owners();
    let closure =
        closure(&package, &context, &bounds, &storage).expect("bounded checked source frame");
    assert_eq!(
        closure.composites.len(),
        4,
        "Wrap, Shape, Other and Payload"
    );
    let environment = environment(&closure, &bounds, &storage);
    let payload = declaration(&context, "Payload");
    let record = environment
        .record(
            payload.key().clone(),
            vec![(
                "flag",
                exact::FieldValue::Present(exact::Value::Boolean(true)),
            )],
            &bounds,
            &storage,
        )
        .expect("record payload");
    let mut nested = Vec::new();
    for name in ["Shape", "Other"] {
        let actual = declaration(&context, name);
        // Structural identity (FSL admitted composites): a Union's type handle is derived from
        // its declaration node, so the facade key and the settled node are the same NodeKey.
        assert_eq!(
            actual.key(),
            actual.node(),
            "type handle and settled node share one structural identity"
        );
        assert_eq!(
            environment.union_key(actual.key().clone()),
            Some(actual.node().clone())
        );
        let members = actual.union_members().expect("owner Union");
        assert_eq!(
            members.iter().map(|m| m.identifier()).collect::<Vec<_>>(),
            ["Empty", "Flag", "Boxed"]
        );
        assert_eq!(
            members[2].payload(),
            [ValueType::Composite(payload.key().clone())]
        );
        let CompositeShape::Union(rebuilt) = environment
            .composite(actual.key(), &bounds, &storage)
            .expect("closure")
            .expect("union declaration")
            .shape()
        else {
            panic!("Union shape retained");
        };
        for (member, rebuilt) in members.iter().zip(rebuilt) {
            assert_eq!(rebuilt.identifier(), member.identifier());
            assert_eq!(rebuilt.positions(), member.payload());
            assert_eq!(rebuilt.member(), Some(member.member()));
        }
        for (member, values) in members.iter().zip([
            vec![],
            vec![exact::Value::Boolean(true)],
            vec![
                record
                    .checked_copy(&bounds, &storage)
                    .expect("bounded record copy"),
            ],
        ]) {
            let value = environment
                .union(
                    actual.key().clone(),
                    member.variant(),
                    values,
                    &bounds,
                    &storage,
                )
                .expect("every member constructs");
            assert!(
                environment
                    .admits(
                        &ValueType::Composite(actual.key().clone()),
                        &value,
                        &bounds,
                        &storage
                    )
                    .expect("owner binding admitted")
            );
            let operand_left = EqualityOperand::typed(ValueType::Composite(actual.key().clone()));
            let operand_right = EqualityOperand::typed(ValueType::Composite(actual.key().clone()));
            let checked = environment
                .check_equality(
                    sv::EqualityOperator::Equal,
                    operand_left,
                    operand_right,
                    &closure.enum_members,
                    &bounds,
                    &storage,
                )
                .expect("Union equality");
            assert_eq!(
                checked.evaluate(&environment, &value, &value, &bounds, &storage),
                exact::Outcome::Completed(true)
            );
            nested.push(value);
        }
    }
    let shape = declaration(&context, "Shape");
    let other = declaration(&context, "Other");
    assert_ne!(shape.key(), other.key());
    assert_ne!(shape.node(), other.node());
    assert!(
        !environment
            .admits(
                &ValueType::Composite(other.key().clone()),
                &nested[0],
                &bounds,
                &storage
            )
            .expect("membership runs")
    );
    let wrap = declaration(&context, "Wrap");
    let members = wrap.union_members().expect("Wrap members");
    assert_eq!(
        members[2].payload(),
        [
            ValueType::Composite(shape.key().clone()),
            ValueType::Composite(other.key().clone())
        ]
    );
    for (index, member) in members.iter().enumerate() {
        let values = match index {
            0 => vec![],
            1 => vec![
                environment
                    .union(
                        shape.key().clone(),
                        shape.union_members().unwrap()[1].variant(),
                        vec![exact::Value::Boolean(true)],
                        &bounds,
                        &storage,
                    )
                    .expect("shape flag"),
            ],
            _ => vec![
                environment
                    .union(
                        shape.key().clone(),
                        shape.union_members().unwrap()[2].variant(),
                        vec![record.checked_copy(&bounds, &storage).expect("record copy")],
                        &bounds,
                        &storage,
                    )
                    .expect("shape boxed"),
                environment
                    .union(
                        other.key().clone(),
                        other.union_members().unwrap()[2].variant(),
                        vec![record.checked_copy(&bounds, &storage).expect("record copy")],
                        &bounds,
                        &storage,
                    )
                    .expect("other boxed"),
            ],
        };
        let value = environment
            .union(
                wrap.key().clone(),
                member.variant(),
                values,
                &bounds,
                &storage,
            )
            .expect("nested Union payload");
        assert!(
            environment
                .admits(
                    &ValueType::Composite(wrap.key().clone()),
                    &value,
                    &bounds,
                    &storage
                )
                .expect("nested membership")
        );
    }
    let unsealed = TypeEnvironment::bounded(
        closure.composites.values().map(|item| {
            item.checked_copy(&bounds, &storage)
                .expect("declaration copy")
        }),
        [],
        Default::default(),
        &bounds,
        &storage,
    )
    .expect("unsealed declarations");
    assert!(
        unsealed
            .union(
                shape.key().clone(),
                shape.union_members().unwrap()[0].variant(),
                vec![],
                &bounds,
                &storage
            )
            .is_err(),
        "sealing is necessary"
    );
}

fn lookup_closure<'ctx>(
    context: &'ctx fsl_replay_spine::admitted::AdmittedContext,
    node: &CheckedNodeId,
    bounds: &exact::Bounds,
    storage: &exact::StorageBudget,
) -> TypeClosure<'ctx> {
    TypeClosure {
        node_keys: std::sync::Arc::new(
            context
                .wire_graph()
                .key(node, bounds, storage)
                .ok()
                .map(|key| (node.clone(), key))
                .into_iter()
                .collect(),
        ),
        ..TypeClosure::default()
    }
}

#[trace("TC-029", "FR-018-AC-44")]
#[test]
fn union_lookup_and_seal_faults_keep_typed_causes_before_equality() {
    let (package, context) = compilation();
    let (bounds, storage) = owners();
    let healthy =
        closure(&package, &context, &bounds, &storage).expect("bounded checked source frame");
    let shape = declaration(&context, "Shape");
    let original = package
        .resolved_graph()
        .nodes
        .iter()
        .find(|node| {
            fsl_package::wire_id::structural_key(&node.node_id, &bounds, &storage)
                .ok()
                .as_ref()
                == Some(shape.node())
        })
        .unwrap();
    let unchanged = environment(&healthy, &bounds, &storage).union_key(shape.key().clone());
    for form in ["record", "tuple"] {
        let mut node = original.clone();
        node.semantic_form = form.into();
        assert_eq!(
            admitted::resolve_composite(
                &context,
                &mut lookup_closure(&context, &node.node_id, &bounds, &storage),
                &node
            ),
            Err(CompositeEqualityRefusal::CompositeContextMismatch {
                declaration: node.node_id.clone()
            })
        );
    }
    let mut renamed = original.clone();
    renamed.declaration.as_mut().unwrap().qualified_name = vec!["Wrong".into()];
    assert!(matches!(
        admitted::resolve_composite(
            &context,
            &mut lookup_closure(&context, &renamed.node_id, &bounds, &storage),
            &renamed
        ),
        Err(CompositeEqualityRefusal::CompositeContextMismatch { .. })
    ));
    let mut unknown = original.clone();
    unknown
        .node_id
        .path
        .push(filament_contract_model::CheckedNodePathSegment::Name(
            "unknown".into(),
        ));
    let unknown_key = fsl_package::wire_id::structural_key(&unknown.node_id, &bounds, &storage)
        .expect("structural unknown key");
    assert_eq!(
        admitted::resolve_composite(
            &context,
            &mut lookup_closure(&context, &unknown.node_id, &bounds, &storage),
            &unknown
        ),
        Err(CompositeEqualityRefusal::UnknownComposite {
            declaration: crate::core::ir::checked_term::KeySpelled(&unknown_key).to_string()
        })
    );
    let mut wrong_kind = original.clone();
    let marker = context.enums().next().expect("genuine enum");
    wrong_kind.node_id = package
        .resolved_graph()
        .nodes
        .iter()
        .find(|node| {
            fsl_package::wire_id::structural_key(&node.node_id, &bounds, &storage)
                .ok()
                .as_ref()
                == Some(marker.key())
        })
        .expect("genuine enum key")
        .node_id
        .clone();
    assert_eq!(
        admitted::resolve_composite(
            &context,
            &mut lookup_closure(&context, &wrong_kind.node_id, &bounds, &storage),
            &wrong_kind
        ),
        Err(CompositeEqualityRefusal::WrongAdmittedKind {
            declaration: crate::core::ir::checked_term::KeySpelled(marker.key()).to_string()
        })
    );
    let library = fsl_replay_spine::spine::SuppliedLibrary {
        identity: "admitted-composites".to_owned(),
        source: fsl_foundation::SourceIdentity::new("test", "admitted-composites.native"),
        path: "admitted-composites.native".to_owned(),
        bytes: fixture::UNION_SOURCE.as_bytes().to_vec(),
    };
    let dependencies = fsl_replay_spine::spine::DependencyInput::new([library]).unwrap();
    let (import_bounds, import_storage) = owners();
    let import_exec = fsl_foundation::exec::Exec::route_root(
        &import_bounds,
        fsl_foundation::exec::StorageOwner::new(import_storage.clone(), "test.union_import"),
    );
    let importer = filament_codegen_core::core::fsl_replay::compile_admitted(
        fsl_replay_spine::spine::compile::CompileRequest::new(
        fsl_replay_spine::spine::compile::CompileUnit {
            source: fsl_foundation::SourceIdentity::new("test", "union-importer.native"),
            package_name: "union-importer".to_owned(),
            path: "union-importer.native",
            bytes:
                br#"language "ix:native" edition "1-draft"; profile v = "filament.value.complete/v1";
        import "admitted-composites" as u;
        function healthy using v(a: Boolean,b: Boolean): Boolean pure { a = b }"#,
        },
        &fsl_model_intake::ModelPackageInput::new(),
        &dependencies,
        Default::default(),
        Default::default(),
        ),
        &import_exec,
    )
    .expect("distinct authentic importer source");
    let owner = context.package_name();
    assert_eq!(
        admitted::resolve_composite(
            importer.context(),
            &mut lookup_closure(
                importer.context(),
                &original.node_id,
                &import_bounds,
                &import_storage
            ),
            original
        ),
        Err(CompositeEqualityRefusal::ForeignComposite {
            declaration: crate::core::ir::checked_term::KeySpelled(shape.node()).to_string(),
            package_name: owner.as_str().to_owned(),
        })
    );
    // Swap a genuine owner declaration under a different handle: no forged member/key. With
    // structural identity every settled node is itself a declared composite key, so the
    // kernel refuses the forged settlement as a duplicate key before it reaches the member
    // binding comparison.
    let mut bindings = healthy.composite_bindings.clone();
    bindings.get_mut(shape.key()).unwrap().declaration = declaration(&context, "Wrap");
    bindings.remove(declaration(&context, "Wrap").key());
    let (bounds, storage) = owners();
    let failure = admit_environment(
        None,
        healthy
            .composites
            .values()
            .map(|item| {
                item.checked_copy(&bounds, &storage)
                    .expect("bounded declaration copy")
            })
            .collect(),
        &bindings,
        &bounds,
        &storage,
    );
    assert!(matches!(
        failure,
        Err(ItemCheckError::Refusal(
            CompositeEqualityRefusal::Declaration {
                cause: DeclarationRefusalCause::DuplicateKey,
                ..
            }
        ))
    ));
    assert_eq!(
        environment(&healthy, &bounds, &storage).union_key(shape.key().clone()),
        unchanged,
        "failed item leaves healthy closure unchanged"
    );
}
