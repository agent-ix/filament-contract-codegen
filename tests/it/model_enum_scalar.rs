// SPDX-License-Identifier: AGPL-3.0-or-later
//! Exact scalar generation over the original FSpec model variant comparison fixture.

#[path = "../model_enum_support/fixture.rs"]
mod fixture;

use filament_contract_codegen::{
    derive_exact_scalar_items, generate_exact_scalar_oracles, ClaimDisposition,
    ExactScalarOperation, EXACT_SCALAR_CRATE_NAME,
};
use filament_exact::ComparisonOperator;
use filament_specification::{ACME_COLORS_COMPARISON_SOURCE, ACME_COLORS_DOMAIN_PACKAGE};
use ix_trace_rs::trace;

#[trace("FR-018-AC-33")]
#[test]
fn model_selected_enum_harnesses_authenticate_complete_empty_invariant_forms() {
    use filament_contract_codegen::{
        generate_enum_scalar_harness, EnumCapability, EnumScalarOutcome, EnumScalarRefusal,
        EnumScalarRequest,
    };

    let source = "language \"ix:native\" edition \"1-draft\";\n\
        profile v = \"filament.value.complete/v1\";\n\
        model M = \"acme/colors\";\n\
        enum LocalColor { Red, Green }\n\
        function localSame using v(a: LocalColor, b: LocalColor): Boolean pure { a = b }\n\
        function localDifferent using v(a: LocalColor, b: LocalColor): Boolean pure { a != b }\n";
    let (compiled, package) = fixture::compile(source, ACME_COLORS_DOMAIN_PACKAGE);
    assert!(package
        .type_invariant_form_rows()
        .is_some_and(<[_]>::is_empty));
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

#[trace("FR-015-AC-181", "TC-025")]
#[test]
fn typed_rule_enum_view_joins_the_admitted_variant_type_by_member_identity() {
    use filament_contract_codegen::{EnumRustAdapter, EnumValueView, EnumVariantMapping};
    use filament_exact::VariantId;

    let (compiled, package) =
        fixture::compile(ACME_COLORS_COMPARISON_SOURCE, ACME_COLORS_DOMAIN_PACKAGE);
    let selected_members = fixture::colors(&compiled, &package);
    let enum_key = selected_members["Red"].variant().owner().clone();
    let declaration = package
        .resolved_graph()
        .nodes
        .iter()
        .find(|node| {
            package
                .structural_key(&node.node_id)
                .and_then(|key| fsl_package::wire_id::structural_key(key).ok())
                .as_ref()
                == Some(&enum_key)
        })
        .expect("the selected model enum declaration is in the admitted package")
        .node_id
        .clone();
    let structural = package
        .structural_key(&declaration)
        .and_then(|key| fsl_package::wire_id::structural_key(key).ok())
        .expect("the admitted enum declaration has an exact structural key");
    let ordered = false; // `acme/colors` declares its Color enum as unordered.
    let mapping_names = [("Green", "Pale"), ("Red", "Warm")];
    let mappings = mapping_names
        .iter()
        .map(|(member, variant)| EnumVariantMapping {
            member: VariantId::new(structural.clone(), *member).expect("member identity"),
            rust_variant: (*variant).to_owned(),
        })
        .collect::<Vec<_>>();
    let view = EnumValueView {
        declaration,
        ordered,
        members: ["Red", "Green"]
            .into_iter()
            .map(|member| selected_members[member].variant())
            .collect(),
        mappings,
    };
    let domain = view.admit(&package).expect("exact package enum join");
    assert_eq!(domain.variant_for_rank(0), Some("Warm"));
    assert_eq!(domain.variant_for_rank(1), Some("Pale"));
    assert_eq!(domain.ranked_variants().count(), selected_members.len());
    assert!(domain
        .validate_rust_enum(&syn::parse_str("pub enum Color { Pale, Warm }").unwrap())
        .is_ok());
    let retained = domain.identity();
    let encoded = serde_json::to_string(&retained).expect("serialize replay enum identity");
    assert_eq!(
        serde_json::from_str::<
            filament_contract_codegen::kani::generate::enum_value::EnumDomainIdentity,
        >(&encoded)
        .expect("decode replay enum identity"),
        retained
    );
    let constructor = domain
        .rust_value_for_rank("Color", "rank")
        .expect("the selected view emits an exhaustive constructor");
    let observer = domain
        .rank_for_rust_value("Color", "value")
        .expect("the selected view emits an exhaustive observer");
    assert!(constructor.contains("0 => Color :: Warm"), "{constructor}");
    assert!(constructor.contains("1 => Color :: Pale"), "{constructor}");
    assert!(observer.contains("Color :: Warm => 0"), "{observer}");
    assert!(observer.contains("Color :: Pale => 1"), "{observer}");

    // This independently swapped adapter remains exhaustive and has the same declaration and
    // rank bounds, but its retained identity differs and rank zero constructs the wrong variant.
    let mut swapped_view = view.clone();
    let first_variant = swapped_view.mappings[0].rust_variant.clone();
    swapped_view.mappings[0].rust_variant = swapped_view.mappings[1].rust_variant.clone();
    swapped_view.mappings[1].rust_variant = first_variant;
    let swapped = swapped_view
        .admit(&package)
        .expect("the adversarial map is still a total bijection");
    assert_ne!(retained, swapped.identity());
    assert_eq!(swapped.variant_for_rank(0), Some("Pale"));
    assert_ne!(domain.variant_for_rank(0), swapped.variant_for_rank(0));

    drop(compiled);
}

#[trace("TC-024", "FR-014-AC-2")]
#[trace("TC-024", "FR-014-AC-6")]
#[test]
fn original_model_enum_eq_ne_generate_and_execute_all_four_truth_arms() {
    let (compiled, package) =
        fixture::compile(ACME_COLORS_COMPARISON_SOURCE, ACME_COLORS_DOMAIN_PACKAGE);
    assert_eq!(fixture::colors(&compiled, &package).len(), 2);
    let functions = [
        "redEqualsRed",
        "redEqualsGreen",
        "redDiffersFromRed",
        "redDiffersFromGreen",
    ];
    let nodes = functions.map(|function| fixture::equality_application(&package, function));
    let items = derive_exact_scalar_items(&package, &nodes)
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
    let oracles = generate_exact_scalar_oracles(&package, &items)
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
