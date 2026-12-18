//! FR-015-AC-48: Codegen consumes the selected FSL proof job and independently compares the
//! producer's typed EntryValues with its checked reader before lowering.

use filament_contract_codegen::{
    generate_checked_rule, CheckedRuleGenerationError, KaniObligationOutcome,
    ObligationDisposition, UnsupportedObligation,
};
use fsl_package::ProofInputError;
use filament_contract_model::{CheckedNodeId, CheckedPackageV2};
use filament_contract_codegen::EntryValueDifference;
use ix_trace_rs::trace;

use super::kani_obligations_state_frame::native_twin::Twin;

fn selected_precondition() -> (crate::common::v2_claim::SourceBackedPackage, CheckedNodeId) {
    Twin::with_bounded_other_precondition().emitted_package("OtherBelowLimit")
}

#[trace("FR-015-AC-48", "TC-025")]
#[test]
fn precondition_job_uses_the_fsl_selected_occurrence_and_entry_values() {
    let (package, clause) = selected_precondition();
    let prepared = crate::common::v2_claim::claim_for(&package, &clause);
    let job = prepared.job();
    assert_eq!(job.package(), package.package());
    assert_eq!(job.claim().node(), &crate::common::v2_claim::resolved_key(&package, &clause));
    assert!(!job.entries().values().is_empty(), "FSL supplied typed entries");
    let entry = &job.entries().values()[0];
    let declaration = match entry.slot() {
        fsl_package::EntryValueSlot::Parameter { declaration, .. } => declaration,
        fsl_package::EntryValueSlot::Field { declaring_type, .. } => declaring_type,
    };
    let semantic = package
        .package()
        .resolved_graph()
        .nodes
        .iter()
        .find(|node| &node.node_id == declaration)
        .expect("FSL's selected declaration exists in the admitted owner document");
    assert!(
        semantic.occurrences.contains(entry.occurrence()),
        "FSL occurrence {:?} absent from checked declaration {:?}",
        entry.occurrence(),
        semantic
    );
    assert!(
        entry.declaration(job.package()).is_ok(),
        "FSL's declaration resolver should resolve its own typed slot: {:?}",
        entry.occurrence()
    );

    let outcome = generate_checked_rule(
        crate::generation_context::generation_context!(),
        &job,
        None,
        crate::common::proof_ceilings::proof_ceilings(),
        filament_contract_codegen::kani::abi::KaniUnwind::Explicit(3),
    )
    .expect("the selected precondition negotiates");
    let KaniObligationOutcome::Emitted {
        v2_clause_harnesses,
        records,
        ..
    } = outcome
    else {
        panic!("the FSL-selected precondition emits a harness");
    };
    assert!(matches!(
        records[0].disposition,
        ObligationDisposition::Supported { .. }
    ), "expected a matched projection, got {:#?}", records[0].disposition);
    assert_eq!(v2_clause_harnesses.len(), 1);
    assert_eq!(v2_clause_harnesses[0].obligation, *job.obligation());
}

#[trace("FR-015-AC-48", "TC-025")]
#[test]
fn an_unbounded_fsl_entry_settles_as_the_checked_refusal() {
    let (package, clause) =
        Twin::with_unbounded_second_parameter_precondition().emitted_package("TwoParameters");
    let prepared = crate::common::v2_claim::claim_for(&package, &clause);
    let job = prepared.job();
    assert!(
        job.entries().values().iter().any(|entry| {
            matches!(
                entry.domain(),
                fsl_package::EntryValueDomain::Integer { bounds: None }
            )
        }),
        "the refusal control uses FSL's actual unbounded parameter projection"
    );
    let outcome = generate_checked_rule(
        crate::generation_context::generation_context!(),
        &job,
        None,
        crate::common::proof_ceilings::proof_ceilings(),
        filament_contract_codegen::kani::abi::KaniUnwind::Explicit(3),
    )
    .expect("the selected item returns a typed disposition");
    let KaniObligationOutcome::Emitted { records, .. } = outcome else {
        panic!("a typed refusal remains an item disposition");
    };
    assert!(matches!(
        records[0].disposition,
        ObligationDisposition::Unsupported { .. }
    ));
}

fn projection_difference(outcome: &KaniObligationOutcome) -> &EntryValueDifference {
    match &outcome.records()[0].disposition {
        ObligationDisposition::Unsupported {
            reason: UnsupportedObligation::ProofEntryProjectionMismatch { difference, .. },
        } => difference,
        other => panic!("expected a typed projection refusal, got {other:?}"),
    }
}

fn generate_crossed(
    package: &CheckedPackageV2,
    claim: &crate::common::v2_claim::PreparedProofJob<'_>,
    projection: &crate::common::v2_claim::PreparedProofJob<'_>,
) -> KaniObligationOutcome {
    let job = crate::common::v2_claim::PreparedProofJob::crossed_job(package, claim, projection);
    generate_checked_rule(
        crate::generation_context::generation_context!(),
        &job,
        None,
        crate::common::proof_ceilings::proof_ceilings(),
        filament_contract_codegen::kani::abi::KaniUnwind::Explicit(3),
    )
    .expect("crossed FSL facts yield a typed item refusal")
}

#[trace("FR-015-AC-48", "TC-025")]
#[test]
fn fsl_identity_and_occurrence_are_carried_from_the_selected_source() {
    let (package, clause) = selected_precondition();
    let prepared = crate::common::v2_claim::claim_for(&package, &clause);
    let job = prepared.job();
    assert_eq!(job.claim().node(), &crate::common::v2_claim::resolved_key(&package, &clause));
    assert_eq!(job.claim(), prepared.occurrence());
    assert_eq!(job.obligation(), prepared.obligation());

    let outcome = generate_checked_rule(
        crate::generation_context::generation_context!(),
        &job,
        None,
        crate::common::proof_ceilings::proof_ceilings(),
        filament_contract_codegen::kani::abi::KaniUnwind::Explicit(3),
    )
    .expect("the FSL-issued identity is accepted");
    let KaniObligationOutcome::Emitted { v2_clause_harnesses, .. } = outcome else {
        panic!("the matching source job emits")
    };
    assert_eq!(v2_clause_harnesses[0].obligation, *prepared.obligation());
}

#[trace("FR-015-AC-48", "TC-025")]
#[test]
fn independently_produced_read_projection_mismatch_is_named() {
    let (target_package, target_clause) = selected_precondition();
    let target = crate::common::v2_claim::claim_for(&target_package, &target_clause);
    // The FSL producer includes only the selected expression's reads for a precondition, so the
    // constant source emits no entry while the target's `other` read emits one.
    let (source_package, source_clause) =
        Twin::with_bounded_other_precondition_condition("true")
            .emitted_package("OtherBelowLimit");
    let source = crate::common::v2_claim::claim_for(&source_package, &source_clause);

    let outcome = generate_crossed(target_package.package(), &target, &source);
    assert_eq!(
        projection_difference(&outcome),
        &EntryValueDifference::Population,
        "{:#?}",
        outcome.records()[0].disposition
    );
}

#[trace("FR-015-AC-48", "TC-025")]
#[test]
fn independently_produced_domain_projection_mismatch_is_named() {
    let (target_package, target_clause) = Twin::with_two_parameter_precondition(
        (0, 500),
        (-5, 10),
        "other < 500 and offset > 0",
    )
    .emitted_package("TwoParameters");
    let target = crate::common::v2_claim::claim_for(&target_package, &target_clause);
    let (source_package, source_clause) = Twin::with_two_parameter_precondition(
        (0, 1000),
        (-5, 10),
        "other < 1000 and offset > 0",
    )
    .emitted_package("TwoParameters");
    let source = crate::common::v2_claim::claim_for(&source_package, &source_clause);

    let outcome = generate_crossed(target_package.package(), &target, &source);
    assert_eq!(
        projection_difference(&outcome),
        &EntryValueDifference::Domain,
        "{:#?}",
        outcome.records()[0].disposition
    );
}

#[trace("FR-015-AC-48", "TC-025")]
#[test]
fn independently_produced_parameter_slots_cannot_be_reassigned() {
    let (target_package, target_clause) = Twin::with_two_bounded_parameter_precondition()
        .emitted_package("TwoParameters");
    let target = crate::common::v2_claim::claim_for(&target_package, &target_clause);
    let (source_package, source_clause) = selected_precondition();
    let source = crate::common::v2_claim::claim_for(&source_package, &source_clause);

    let outcome = generate_crossed(target_package.package(), &target, &source);
    assert!(matches!(
        projection_difference(&outcome),
        EntryValueDifference::ParameterPosition | EntryValueDifference::Population
    ), "{:#?}", outcome.records()[0].disposition);
}

#[trace("FR-015-AC-48", "TC-025")]
#[test]
fn a_producer_occurrence_not_present_in_the_admitted_package_is_refused() {
    let (target_package, target_clause) = selected_precondition();
    let target = crate::common::v2_claim::claim_for(&target_package, &target_clause);
    let (foreign_package, foreign_clause) =
        Twin::with_two_bounded_parameter_precondition().emitted_package("TwoParameters");
    let foreign = crate::common::v2_claim::claim_for(&foreign_package, &foreign_clause);

    let job = crate::common::v2_claim::PreparedProofJob::crossed_job(
        target_package.package(),
        &foreign,
        &target,
    );
    let error = generate_checked_rule(
        crate::generation_context::generation_context!(),
        &job,
        None,
        crate::common::proof_ceilings::proof_ceilings(),
        filament_contract_codegen::kani::abi::KaniUnwind::Explicit(3),
    )
    .expect_err("a foreign producer occurrence is not present in the admitted package");
    assert!(matches!(
        error,
        CheckedRuleGenerationError::Input(ProofInputError::ProjectionUnavailable(_))
    ));
}

#[trace("FR-015-AC-48", "TC-025")]
#[test]
fn independently_produced_field_owner_mismatch_is_named() {
    let (target_package, target_clause) =
        Twin::with_vault_balance_precondition().emitted_package("BalanceAboveFloor");
    let target = crate::common::v2_claim::claim_for(&target_package, &target_clause);
    let (source_package, source_clause) =
        Twin::with_vault_balance_invariant().emitted_package("BalanceNonnegative");
    let source = crate::common::v2_claim::claim_for(&source_package, &source_clause);

    let outcome = generate_crossed(target_package.package(), &target, &source);
    assert_eq!(
        projection_difference(&outcome),
        &EntryValueDifference::FieldOwner,
        "{:#?}",
        outcome.records()[0].disposition
    );
}

#[trace("FR-015-AC-48", "TC-025")]
#[test]
fn a_field_declaration_outside_the_admitted_closure_is_refused() {
    let (target_package, target_clause) =
        Twin::with_balance_field_precondition().emitted_package("BalanceAboveFloor");
    let target = crate::common::v2_claim::claim_for(&target_package, &target_clause);
    let (source_package, source_clause) =
        Twin::with_vault_balance_invariant().emitted_package("BalanceNonnegative");
    let source = crate::common::v2_claim::claim_for(&source_package, &source_clause);

    let outcome = generate_crossed(target_package.package(), &target, &source);
    assert_eq!(
        projection_difference(&outcome),
        &EntryValueDifference::Declaration,
        "{:#?}",
        outcome.records()[0].disposition
    );
}

#[trace("FR-015-AC-48", "TC-025")]
#[test]
fn invariant_without_user_binding_stops_before_disposition() {
    let (target_package, target_clause) =
        Twin::with_vault_balance_invariant().emitted_package("BalanceNonnegative");
    let target = crate::common::v2_claim::claim_for(&target_package, &target_clause);
    let (source_package, source_clause) =
        Twin::with_balance_invariant().emitted_package("BalanceNonnegative");
    let source = crate::common::v2_claim::claim_for(&source_package, &source_clause);

    // Invariant proof preparation requires a bound user implementation. These isolated source
    // fixtures intentionally omit one, so the public route stops with its typed binding error
    // before the invariant comparison can settle an item disposition.
    let job = crate::common::v2_claim::PreparedProofJob::crossed_job(
        target_package.package(),
        &target,
        &source,
    );
    let error = generate_checked_rule(
        crate::generation_context::generation_context!(),
        &job,
        None,
        crate::common::proof_ceilings::proof_ceilings(),
        filament_contract_codegen::kani::abi::KaniUnwind::Explicit(3),
    )
    .expect_err("invariant generation requires a source-backed user binding");
    assert!(matches!(error, CheckedRuleGenerationError::MissingUserBinding { .. }));
}
