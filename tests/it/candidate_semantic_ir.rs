// SPDX-License-Identifier: AGPL-3.0-or-later
//! Candidate extraction-frontend output through the current FSL and Codegen readers.

#[path = "../model_enum_support/fixture.rs"]
mod fixture;

use std::path::PathBuf;

use filament_contract_codegen::{
    derive_exact_scalar_items, generate_exact_scalar_oracles, ClaimDisposition,
    ExactScalarOperation,
};
use filament_exact::ComparisonOperator;
use filament_specification::ACME_COLORS_COMPARISON_SOURCE;
use ix_trace_rs::trace;

#[trace("FR-018-AC-33", "FR-014-AC-2", "FR-014-AC-6")]
#[test]
fn candidate_lift_document_refuses_bad_copy_and_restores_through_current_codegen_reader() {
    let fixture_root =
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/candidate-semantic-ir");
    let output = tempfile::tempdir().expect("candidate lift output directory");
    let request = agent_ix_extraction_frontend::LiftRequest {
        bundle_root: fixture_root.join("bundle"),
        module_roots: vec![fixture_root.join("modules/colors")],
        out: output.path().join("semantic-ir.json"),
        diagnostics: None,
    };
    let candidate_document = match agent_ix_extraction_frontend::lift(&request) {
        agent_ix_extraction_frontend::LiftOutcome::Written { document, .. } => document,
        outcome => panic!("candidate frontend must write the enum document: {outcome:?}"),
    };
    assert_eq!(
        std::fs::read(&request.out).expect("lifted output file"),
        candidate_document,
        "the returned bytes must be the bytes the producer writes"
    );

    let mut invalid_value: serde_json::Value =
        serde_json::from_slice(&candidate_document).expect("candidate JSON document");
    invalid_value["contractVersion"] = serde_json::Value::String("9.9.9".to_owned());
    let invalid_document = serde_json::to_vec(&invalid_value).expect("invalid JSON copy");
    let bounds = filament_exact::Bounds::new(
        fsl_foundation::setting::default_value_limits(),
        filament_exact::Cancel::new(),
    );
    let storage =
        filament_exact::StorageBudget::new(filament_exact::StorageClass::Workspace, 1 << 24);
    match fsl_model_intake::package_input([invalid_document.as_slice()], &bounds, &storage) {
        Err(fsl_model_intake::ReadFailure::Refused(refusal)) => {
            assert_eq!(refusal.code, fsl_foundation::Code::InvalidModelBinding);
            assert!(matches!(
                refusal.cause,
                fsl_model_intake::ModelRefusalCause::IntakeMalformedDeclaration { .. }
            ));
        }
        Err(fsl_model_intake::ReadFailure::Stopped(stop)) => {
            panic!("invalid candidate copy unexpectedly stopped: {stop:?}")
        }
        Ok(_) => panic!("unsupported contract version must be refused"),
    }

    let document = std::str::from_utf8(&candidate_document).expect("candidate document UTF-8");
    let (compiled, package) = fixture::compile(ACME_COLORS_COMPARISON_SOURCE, document);
    assert_eq!(fixture::colors(&compiled, &package).len(), 2);

    let bounds = filament_exact::Bounds::new(
        fsl_foundation::setting::default_value_limits(),
        filament_exact::Cancel::new(),
    );
    let storage =
        filament_exact::StorageBudget::new(filament_exact::StorageClass::Workspace, 1 << 24);
    let functions = ["redEqualsRed", "redDiffersFromGreen"];
    let nodes = functions.map(|function| fixture::equality_application(&package, function));
    let items = derive_exact_scalar_items(&package, &nodes, &bounds, &storage)
        .expect("candidate enum comparisons derive")
        .into_iter()
        .zip([ComparisonOperator::Equal, ComparisonOperator::NotEqual])
        .map(|(item, operator)| {
            let item = item.expect("candidate enum comparison is supported");
            assert_eq!(
                item.operation,
                ExactScalarOperation::EnumComparison { operator }
            );
            item
        })
        .collect::<Vec<_>>();
    let generated = generate_exact_scalar_oracles(&package, &items, &bounds, &storage)
        .expect("candidate enum comparisons generate");
    for node in &nodes {
        let claim = generated
            .claim_map
            .items
            .iter()
            .find(|claim| &claim.node_id == node)
            .expect("each candidate enum comparison has a claim");
        assert!(
            matches!(claim.result, ClaimDisposition::Generated(_)),
            "candidate enum comparison must generate: {claim:?}"
        );
    }
}
