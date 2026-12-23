// SPDX-License-Identifier: AGPL-3.0-or-later
//! Execute reconstructed union operands with their original admitted member bindings.
mod generated {
    include!(concat!(env!("CARGO_MANIFEST_DIR"), "/src/lib.rs"));
    include!(concat!(env!("CARGO_MANIFEST_DIR"), "/names.rs"));
}

#[ix_trace_rs::trace("FR-018-AC-2", "FR-018-AC-8", "FR-018-AC-17", "TC-029")]
#[test]
fn reconstructed_union_members_execute_equality() {
    let bounds = filament_exact::Bounds::new(
        filament_exact::ValueLimits {
            integer_bits: u64::MAX,
            decimal_digits: u64::MAX,
            scale_expansion: u64::MAX,
            text_input_bytes: u64::MAX,
            text_scalars: u64::MAX,
            normalized_scalars: u64::MAX,
            unit_edges: u64::MAX,
            value_occurrences: u64::MAX,
        },
        filament_exact::Cancel::new(),
    );
    let storage =
        filament_exact::StorageBudget::new(filament_exact::StorageClass::Workspace, u64::MAX);
    let exec = fsl_foundation::exec::Exec::route_root(
        &bounds,
        fsl_foundation::exec::StorageOwner::new(storage.clone(), "test.admitted_union_compile"),
    );
    let compiled = fsl_replay::compile_admitted(
        fsl_replay::CompileRequest::new(
            fsl_replay::CompileUnit {
                source: fsl_replay::SourceIdentity::new("test", "union.native"),
                package_name: "union-identifier".to_owned(),
                path: "union.native",
                bytes: include_bytes!(concat!(env!("CARGO_MANIFEST_DIR"), "/original.native")),
            },
            &fsl_replay::ModelPackageInput::new(),
            &fsl_replay::DependencyInput::default(),
            fsl_replay::StageLimits::default(),
            fsl_replay::ReplayLimits::default(),
        ),
        &exec,
    )
    .expect("same original union context");
    let prepared = generated::environment_shape(Some(compiled.context()), &bounds, &storage)
        .expect("rebuild union members using validated Identifier values");
    let declaration = compiled
        .context()
        .composites()
        .find(|item| item.union_members().is_some())
        .expect("original union");
    let values = declaration
        .union_members()
        .unwrap()
        .iter()
        .map(|member| {
            let payload = if member.payload().is_empty() {
                vec![]
            } else {
                vec![filament_exact::Value::Boolean(true)]
            };
            let original = member.member();
            let copy = filament_exact::UnionMember::construct(
                original.declaration().clone(),
                original.identifier().to_owned(),
                &bounds,
                &storage,
            )
            .expect("admitted member within bounds");
            match filament_exact::UnionValue::construct_admitted(copy, payload, &bounds, &storage) {
                filament_exact::Outcome::Completed(value) => value,
                other => panic!("admitted union value refused: {other:?}"),
            }
        })
        .collect::<Vec<_>>();
    for (left, right, expected) in [
        (&values[0], &values[0], true),
        (&values[1], &values[1], true),
        (&values[0], &values[1], false),
    ] {
        assert_eq!(
            generated::oracle_shape(&prepared, left, right, &bounds, &storage),
            filament_exact::Outcome::Completed(expected)
        );
    }
}
