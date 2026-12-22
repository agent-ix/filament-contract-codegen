// SPDX-License-Identifier: AGPL-3.0-or-later
//! Authentic inline Integer operands for the composite equality generator.

use super::admitted_enum_equality::{checked, generate_items};
use filament_contract_codegen::{
    ClaimDisposition, CompositeEqualityItem, CompositeEqualityRefusal, EqualityOperandDescriptor,
    EqualityOperatorKind,
};
use filament_contract_model::{CheckedNodeTag, CheckedTerm, LiteralKind};
use ix_trace_rs::trace;

const SOURCE: &str = "language \"ix:native\" edition \"1-draft\";\n\
    profile v = \"filament.value.complete/v1\";\n\
    function literal_equal using v(): Boolean pure { 2 = 2 }\n";

#[trace("FR-018-AC-47", "TC-029")]
#[test]
fn genuine_inline_integer_literals_generate_and_wrong_descriptor_refuses() {
    let bounds = filament_exact::Bounds::new(
        fsl_foundation::setting::default_value_limits(),
        filament_exact::Cancel::new(),
    );
    let storage =
        filament_exact::StorageBudget::new(filament_exact::StorageClass::Workspace, 1 << 20);
    let exec = fsl_foundation::exec::Exec::route_root(
        &bounds,
        fsl_foundation::exec::StorageOwner::new(storage, "storage.builder_bytes"),
    );
    let compiled = fsl_replay::compile_admitted(
        fsl_replay::CompileRequest::new(
            fsl_replay::CompileUnit {
                source: fsl_replay::SourceIdentity::new("test", "inline-integer-equality.native"),
                package_name: "inline-integer-equality".to_owned(),
                path: "inline-integer-equality.native",
                bytes: SOURCE.as_bytes(),
            },
            &crate::empty_model_packages(),
            &fsl_replay::DependencyInput::default(),
            fsl_replay::StageLimits::default(),
            fsl_replay::ReplayLimits::default(),
        ),
        &exec,
    )
    .expect("genuine FSL source compiles");
    let package = checked(&compiled, &[]);
    let expression = package
        .resolved_graph()
        .nodes
        .iter()
        .find(|node| {
            node.node_tag.as_ref() == CheckedNodeTag::Expression.as_wire()
                && node.semantic_form.as_ref() == "binary"
        })
        .expect("genuine checked equality expression");
    let CheckedTerm::Application { arguments, .. } = &expression.body else {
        panic!("binary expression has an application body")
    };
    let [CheckedTerm::Literal {
        type_id: left,
        value_kind: LiteralKind::Integer,
        ..
    }, CheckedTerm::Literal {
        type_id: right,
        value_kind: LiteralKind::Integer,
        ..
    }] = &arguments[..]
    else {
        panic!("the checked source retains both inline literals: {arguments:?}")
    };
    assert_eq!(left, right);
    assert!(package.resolved_graph().nodes.iter().any(|node| {
        node.node_id == *left
            && node.node_tag.as_ref() == CheckedNodeTag::ScalarType.as_wire()
            && node.semantic_form.as_ref() == "integer"
    }));
    let healthy = CompositeEqualityItem {
        node_id: expression.node_id.clone(),
        operator: EqualityOperatorKind::Equal,
        left: EqualityOperandDescriptor::typed(left.clone()),
        right: EqualityOperandDescriptor::typed(right.clone()),
    };
    let baseline = generate_items(&package, None, std::slice::from_ref(&healthy), &[])
        .expect("the real package lowers for generation");
    let [claim] = &baseline.claim_map.items[..] else {
        panic!("one baseline claim")
    };
    assert!(
        matches!(claim.result, ClaimDisposition::Generated(_)),
        "inline Integer literals must generate: {:?}",
        claim.result
    );
    let ClaimDisposition::Generated(generated) = &claim.result else {
        panic!("the source-backed equality must generate")
    };
    let names = format!(
        "pub use self::{{{} as environment_literal_equal, {} as oracle_literal_equal}};\n",
        generated.environment_symbol, generated.oracle_symbol
    );
    super::exact_scalar_agreement::run_agreement_cases(
        "inline-integer-equality",
        baseline
            .artifacts
            .iter()
            .map(|artifact| (artifact.path.as_str(), artifact.contents.as_str())),
        &[("names.rs", names.as_str())],
        "tests/inline_integer_equality_support/agreement_cases.rs",
    );

    let boolean = expression.semantic_type.clone();
    assert_ne!(boolean, *left);
    let wrong = CompositeEqualityItem {
        left: EqualityOperandDescriptor::typed(boolean.clone()),
        ..healthy.clone()
    };
    let mixed = generate_items(
        &package,
        None,
        &[healthy, wrong],
        std::slice::from_ref(&boolean),
    )
    .expect("both descriptors receive a disposition");
    assert_eq!(mixed.claim_map.items.len(), 2);
    let generated = mixed
        .claim_map
        .items
        .iter()
        .find(|claim| matches!(claim.result, ClaimDisposition::Generated(_)))
        .expect("healthy sibling remains generated");
    assert_eq!(&generated.result, &baseline.claim_map.items[0].result);
    let refused = mixed
        .claim_map
        .items
        .iter()
        .find(|claim| matches!(claim.result, ClaimDisposition::Refused { .. }))
        .expect("mistyped descriptor refuses");
    assert!(matches!(
        &refused.result,
        ClaimDisposition::Refused {
            refusal: CompositeEqualityRefusal::OperandTypeMismatch {
                position: 0,
                expected,
                found: Some(found)
            }
        } if expected == &boolean && found == left
    ));
    fn emitted(artifacts: &[filament_contract_codegen::Artifact]) -> &str {
        artifacts
            .iter()
            .find(|artifact| artifact.path == "src/lib.rs")
            .expect("generated Rust library")
            .contents
            .as_str()
    }
    let mixed_lib = emitted(&mixed.artifacts);
    assert_eq!(mixed_lib.matches("pub fn oracle_").count(), 1);
    assert_eq!(mixed_lib.matches("pub fn environment_").count(), 1);
    assert_eq!(
        mixed_lib,
        emitted(&baseline.artifacts),
        "refusal emits no function and leaves the healthy oracle code unchanged"
    );
}
