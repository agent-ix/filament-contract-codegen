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
use filament_contract_model::{CheckedOccurrenceRole, RequirementRecord, SelectedExactIdentities};
use filament_exact::{
    Bounds as ExecutionBounds, Cancel, NodeKey, PopulationId, StorageBudget, StorageClass,
    ValueType,
};
use fsl_proof_ir::{
    shape::{Declarations, DomainSite, Nominal, ReferenceDomain},
    term::{Bounds, DiagnosticCode, Emit, Op, ProofRefusal},
};
use ix_trace_rs::trace;

use super::kani_obligations_state_frame::native_twin::Twin;

struct OriginalTypes(SelectedExactIdentities);

impl<'a> Declarations<'a> for OriginalTypes {
    fn exact_identities(&self) -> &SelectedExactIdentities {
        &self.0
    }

    fn nominal(&self, _: &NodeKey) -> Option<Nominal<'a>> {
        None
    }

    fn reference(
        &self,
        _: DomainSite<'_, 'a>,
    ) -> Result<Option<ReferenceDomain<'a>>, ProofRefusal<'a>> {
        Ok(None)
    }

    fn population(
        &self,
        _: DomainSite<'_, 'a>,
    ) -> Result<Option<(&'a ValueType, &'a PopulationId)>, ProofRefusal<'a>> {
        Ok(None)
    }
}

#[test]
#[trace("FR-015-AC-191", "FR-015-AC-192", "FR-015-AC-193")]
fn original_precondition_renders_its_checked_value_assertion_and_cover() {
    let twin = Twin::with_deposit_parameter().with_model_profile_declaration(
        "\npre Ready using v on Bank::Account::deposit { not other }\n",
    );
    let (package, claim) = twin.emitted_package("Ready");
    let bounds = ExecutionBounds::new(
        filament_codegen_kani_gen::kani::abi::SCALAR_HARNESS_LIMITS,
        Cancel::new(),
    );
    let storage = StorageBudget::new(StorageClass::Workspace, 1 << 26);
    let requirement = package
        .requirement_items()
        .iter()
        .find(|row| {
            row.claim == claim
                && row.occurrence.role == CheckedOccurrenceRole::Claim
                && matches!(&row.record, Some(RequirementRecord::OperationContract(_)))
        })
        .unwrap();
    let original =
        Occurrence::from_checked(&package, &requirement.claim, &requirement.occurrence).unwrap();
    let declarations = OriginalTypes(SelectedExactIdentities::default());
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
        &bounds,
        &storage,
    )
    .unwrap();
    let member = types.member().unwrap();
    let prepared = prepare(&member, &bounds, &storage).unwrap();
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
    let cover = program.blocks()[program.entry().ordinal() as usize]
        .body()
        .iter()
        .find(|instruction| matches!(instruction.operation(), Op::Cover))
        .unwrap();
    let [cover_value] = cover.inputs() else {
        panic!("the original feasibility cover consumes one Boolean");
    };
    assert!(contents.contains(&format!("let cg_proof_{condition}: bool = !cg_proof_")));
    assert!(contents.contains(&format!("assert!(Some(cg_proof_{condition}).is_some()")));
    assert!(contents.contains(&format!("kani::cover!(cg_proof_{},", cover_value.ordinal())));
    assert_eq!(contents.matches("kani::any").count(), 1);

    let fresh = prepare(&member, &bounds, &storage).unwrap();
    let fresh_material = KaniMaterial::admit(&fresh).unwrap();
    assert!(matches!(
        emitter.emit(&fresh_material),
        Err(ProofRefusal::Admission(refusal)) if refusal.code() == DiagnosticCode::ForeignOwner
    ));
}
