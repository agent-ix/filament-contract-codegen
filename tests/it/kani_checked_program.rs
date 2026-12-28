// SPDX-License-Identifier: AGPL-3.0-or-later
//! Render an authored checked obligation through the ordinary Kani writer.

use filament_codegen_core::core::{
    identity::HarnessPath,
    proof_material::{
        prepare, Invocation, KaniMaterial, MemberOrigin, Occurrence, RuleKind, SourceReadTypes,
        SourceSelection,
    },
};
use filament_codegen_kani_gen::kani::{
    abi::{KaniSolver, KaniUnwind},
    generate::checked_program::KaniProgramEmitter,
};
use filament_contract_model::{CheckedOccurrenceRole, RequirementRecord};
use fsl_proof_ir::term::{Bounds, DiagnosticCode, Emit, Op, ProofRefusal};
use ix_trace_rs::trace;

use super::kani_population_material::{model, with_imported_model, OriginalTypes};

#[test]
#[trace("FR-015-AC-191", "FR-015-AC-192", "FR-015-AC-193")]
fn original_precondition_renders_its_checked_value_assertion_and_cover() {
    with_imported_model(
        model(),
        "",
        "pre Ready using v on M::Node::visit { not false }",
        1 << 26,
        |bare, _, _, bounds, storage| {
            let package = bare.package();
            let requirement = package
                .requirement_items()
                .iter()
                .find(|row| {
                    row.occurrence.role == CheckedOccurrenceRole::Claim
                        && matches!(&row.record, Some(RequirementRecord::OperationContract(_)))
                })
                .unwrap();
            let original =
                Occurrence::from_checked(package, &requirement.claim, &requirement.occurrence)
                    .unwrap();
            let declarations = OriginalTypes(bare.identities().unwrap());
            let proof_bounds = Bounds::admit(Box::new([]), Box::new([]), 0, None).unwrap();
            let invocation = Invocation::<(), ()>::InputsOnly;
            let types = SourceReadTypes::project(
                SourceSelection {
                    origin: MemberOrigin::Requirement(requirement),
                    original,
                    rule: RuleKind::Precondition,
                    scope: &proof_bounds,
                    invocation: &invocation,
                },
                &declarations,
                bounds,
                storage,
            )
            .unwrap();
            let member = types.member().unwrap();
            let prepared = prepare(&member, bounds, storage).unwrap();
            let material = KaniMaterial::admit(&prepared).unwrap();
            let program = material.program();
            let goal = program.goals().next().unwrap();
            let path = HarnessPath {
                module: "checked_precondition".try_into().unwrap(),
                harness: "check_ready".try_into().unwrap(),
            };
            let mut emitter = KaniProgramEmitter::new(
                goal.evidence(),
                path.clone(),
                KaniUnwind::Explicit(1),
                KaniSolver::Cadical,
            );
            let emitted = emitter.emit(&material).unwrap();
            assert_eq!(emitted.goal(), goal.evidence());
            let contents = &emitted.rust().contents;
            syn::parse_file(contents).expect("the existing writer emits valid Rust");
            let condition = goal.condition().ordinal();
            let cover = program
                .site_instructions()
                .find(|instruction| matches!(instruction.operation(), Op::Cover))
                .unwrap();
            let [cover_value] = cover.inputs() else {
                panic!("the original feasibility cover consumes one Boolean");
            };
            assert!(contents.contains(&format!("let cg_proof_{condition}: bool = !cg_proof_")));
            assert!(contents.contains(&format!("assert!(Some(cg_proof_{condition}).is_some()")));
            assert!(contents.contains(&format!("kani::cover!(cg_proof_{},", cover_value.ordinal())));
            assert!(!contents.contains("kani::any"));

            let fresh = prepare(&member, bounds, storage).unwrap();
            let fresh_material = KaniMaterial::admit(&fresh).unwrap();
            assert!(matches!(
                emitter.emit(&fresh_material),
                Err(ProofRefusal::Admission(refusal)) if refusal.code() == DiagnosticCode::ForeignOwner
            ));
        },
    );
}
