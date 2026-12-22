// SPDX-License-Identifier: AGPL-3.0-or-later
//! Exact scalar generation over the original FSpec model variant comparison fixture.

#[path = "../model_enum_support/fixture.rs"]
mod fixture;

use filament_contract_codegen::{
    ClaimDisposition, EXACT_SCALAR_CRATE_NAME, ExactScalarOperation, derive_exact_scalar_items,
    generate_exact_scalar_oracles,
};
use filament_exact::ComparisonOperator;
use filament_specification::{ACME_COLORS_COMPARISON_SOURCE, ACME_COLORS_DOMAIN_PACKAGE};
use ix_trace_rs::trace;

#[trace("FR-018-AC-33")]
#[test]
fn model_selected_enum_harnesses_authenticate_complete_empty_invariant_forms() {
    use filament_contract_codegen::{
        EnumCapability, EnumScalarOutcome, EnumScalarRefusal, EnumScalarRequest,
        generate_enum_scalar_harness,
    };

    let source = "language \"ix:native\" edition \"1-draft\";\n\
        profile v = \"filament.value.complete/v1\";\n\
        model M = \"acme/colors\";\n\
        enum LocalColor { Red, Green }\n\
        function localSame using v(a: LocalColor, b: LocalColor): Boolean pure { a = b }\n\
        function localDifferent using v(a: LocalColor, b: LocalColor): Boolean pure { a != b }\n";
    let (compiled, package) = fixture::compile(source, ACME_COLORS_DOMAIN_PACKAGE);
    let bounds = filament_exact::Bounds::new(
        fsl_foundation::setting::default_value_limits(),
        filament_exact::Cancel::new(),
    );
    let storage =
        filament_exact::StorageBudget::new(filament_exact::StorageClass::Workspace, 1 << 24);
    assert!(
        package
            .type_invariant_form_rows()
            .is_some_and(<[_]>::is_empty)
    );
    let changed_source = source.replace("localSame", "renamedLocalSame");
    let (other, _) = fixture::compile(&changed_source, ACME_COLORS_DOMAIN_PACKAGE);
    assert_eq!(
        compiled.context().package_name(),
        other.context().package_name()
    );
    assert_ne!(
        compiled.context().package_bytes(),
        other.context().package_bytes()
    );
    for function in ["localSame", "localDifferent"] {
        let node = fixture::equality_application(&package, function);
        let request = |context| EnumScalarRequest {
            bounds: &bounds,
            storage: &storage,
            source: &package,
            context: Some(context),
            node_id: &node,
            ceilings: crate::common::proof_ceilings::proof_ceilings(),
            unwind: filament_contract_codegen::kani::abi::KaniUnwind::Explicit(1),
            requirement_occurrence: None,
            has_path_condition: false,
            ordinal: 0,
        };
        let generated = generate_enum_scalar_harness(&request(compiled.context()));
        assert!(
            matches!(generated, EnumScalarOutcome::Supported(_)),
            "the original enum owner must authenticate: {generated:?}"
        );
        assert!(matches!(
            generate_enum_scalar_harness(&request(other.context())),
            EnumScalarOutcome::Refused(EnumScalarRefusal::Unsupported {
                capability: EnumCapability::OwnerAdmittedContext,
                ..
            })
        ));
    }
}

#[trace("TC-024", "FR-014-AC-2")]
#[trace("TC-024", "FR-014-AC-6")]
#[test]
fn original_model_enum_eq_ne_generate_and_execute_all_four_truth_arms() {
    let (compiled, package) =
        fixture::compile(ACME_COLORS_COMPARISON_SOURCE, ACME_COLORS_DOMAIN_PACKAGE);
    let bounds = filament_exact::Bounds::new(
        fsl_foundation::setting::default_value_limits(),
        filament_exact::Cancel::new(),
    );
    let storage =
        filament_exact::StorageBudget::new(filament_exact::StorageClass::Workspace, 1 << 24);
    assert_eq!(fixture::colors(&compiled, &package).len(), 2);
    let functions = [
        "redEqualsRed",
        "redEqualsGreen",
        "redDiffersFromRed",
        "redDiffersFromGreen",
    ];
    let nodes = functions.map(|function| fixture::equality_application(&package, function));
    let items = derive_exact_scalar_items(&package, &nodes, &bounds, &storage)
        .expect("the admitted package graph derives the requested exact scalar items")
        .into_iter()
        .zip([
            ComparisonOperator::Equal,
            ComparisonOperator::Equal,
            ComparisonOperator::NotEqual,
            ComparisonOperator::NotEqual,
        ])
        .map(|(item, operator)| {
            let item = item.expect("an admitted original model variant comparison derives");
            assert_eq!(
                item.operation,
                ExactScalarOperation::EnumComparison { operator }
            );
            item
        })
        .collect::<Vec<_>>();
    let oracles = generate_exact_scalar_oracles(&package, &items, &bounds, &storage)
        .expect("original model variant comparisons generate");
    let aliases = nodes
        .iter()
        .zip(functions)
        .map(|(node, name)| {
            let claim = oracles
                .claim_map
                .items
                .iter()
                .find(|claim| &claim.node_id == node)
                .expect("the exact requested application has a claim");
            let ClaimDisposition::Generated(generated) = &claim.result else {
                panic!("model enum comparison refused: {claim:?}");
            };
            (generated.symbol.clone(), name.to_owned())
        })
        .collect::<Vec<_>>();
    let names = super::exact_scalar_agreement::names_file(EXACT_SCALAR_CRATE_NAME, &aliases, "");
    // The agreement fixture consumes the native reader; it is not part of the emitted oracle.
    let artifacts = oracles
        .artifacts
        .iter()
        .map(|artifact| {
            let contents = if artifact.path == "Cargo.toml" {
                artifact.contents.replacen(
                    "[dependencies]\n",
                    &format!(
                        "[dependencies]\nfilament-contract-model = {{ {} }}\n",
                        filament_contract_codegen::MODEL_DEPENDENCY_SOURCE
                    ),
                    1,
                )
            } else {
                artifact.contents.clone()
            };
            (artifact.path.clone(), contents)
        })
        .collect::<Vec<_>>();
    super::exact_scalar_agreement::run_agreement_cases(
        "original-model-enum-comparisons",
        artifacts
            .iter()
            .map(|(path, contents)| (path.as_str(), contents.as_str())),
        &[
            ("names.rs", &names),
            ("colors.native", ACME_COLORS_COMPARISON_SOURCE),
            ("colors.json", ACME_COLORS_DOMAIN_PACKAGE),
        ],
        "tests/model_enum_support/agreement_cases.rs",
    );
}
