// SPDX-License-Identifier: AGPL-3.0-or-later
//! Kani's concrete resolver loan over an FSL prepared member.

use filament_codegen_rule_function::{RangeFacts, ResolveCode, ResolveError, ResolvedFunction};
use filament_codegen_user_source::UserSourceSnapshot;
use filament_exact::{Bounds, StorageBudget};
use fsl_package::{BoundItem, ObligationIdentity};
use fsl_proof_ir::term::{
    BoundId, CheckedOperation, Diagnostic, DiagnosticCode, EffectSet, Emit, Encoding, Invocation,
    Material, PhysicalPlan, PreparedMember, ProgramId, Receipt, Representation,
};
use ix_trace_rs::implements;

use super::rule_function::{RuleFunctionLink, link_error};
use crate::core::requirement::RequirementOccurrence;

/// Immutable resolver custody for one checked call in one proof program.
///
/// The original FSL invocation projection is retained as data. It is not
/// execution or proof authority. This type does not attest to compiler
/// expansion or dependency closure; consumers must refuse execution until
/// that evidence is available.
#[derive(Debug)]
pub struct CheckedResolverLoan<'member, 'program, Job> {
    program: ProgramId,
    operation: CheckedOperation<'program>,
    job: &'member Job,
    selected: &'member BoundItem,
    obligation: ObligationIdentity,
    source: &'member UserSourceSnapshot,
    original_invocation: &'member Invocation<'program, UserSourceSnapshot, ResolvedFunction>,
    resolved: ResolvedFunction,
    adapter: [u8; 32],
    closure: [u8; 32],
    effects: &'member EffectSet,
}

impl<'member, 'program, Job> CheckedResolverLoan<'member, 'program, Job> {
    /// Exact checked program identity.
    pub const fn program_id(&self) -> ProgramId {
        self.program
    }
    /// Exact checked operation retained by the program.
    pub const fn operation(&self) -> CheckedOperation<'program> {
        self.operation
    }
    /// Exact selected FSL binding export.
    pub const fn selected(&self) -> &'member BoundItem {
        self.selected
    }
    /// Claim identity derived from the selected bound item.
    pub const fn obligation(&self) -> &ObligationIdentity {
        &self.obligation
    }
    /// Sealed source snapshot used by Codegen's resolver.
    pub const fn source(&self) -> &'member UserSourceSnapshot {
        self.source
    }
    /// Concrete Rust item and ABI resolved from the checked binding.
    pub const fn resolved(&self) -> &ResolvedFunction {
        &self.resolved
    }
    /// Original effect census retained by the checked program.
    pub const fn effects(&self) -> &'member EffectSet {
        self.effects
    }
    /// Original FSL invocation projection, retained as data only.
    pub const fn original_invocation(
        &self,
    ) -> &'member Invocation<'program, UserSourceSnapshot, ResolvedFunction> {
        self.original_invocation
    }
}

/// Kani plan paired to the exact FSL source job, program and checked operation.
#[derive(Debug)]
pub struct PreparedResolverPlan<'member, 'program, Job> {
    loan: CheckedResolverLoan<'member, 'program, Job>,
    encodings: Vec<Encoding<'member, ()>>,
    layout: Box<[Representation]>,
    unwind: Box<[BoundId]>,
    lemmas: Box<[Receipt]>,
}

impl<'member, 'program: 'member, Job> PreparedResolverPlan<'member, 'program, Job> {
    /// Resolve the selected binding against a sealed source snapshot.
    #[implements("FSpec-FR-451-AC-1")]
    pub fn resolve(
        prepared: &'member PreparedMember<'program, Job, UserSourceSnapshot, ResolvedFunction>,
        link: RuleFunctionLink<'member>,
        source: &'member UserSourceSnapshot,
        facts: &RangeFacts,
        bounds: &Bounds,
        storage: &StorageBudget,
    ) -> Result<Self, ResolveError> {
        let program = prepared.program();
        let operation = prepared.operation().ok_or_else(|| {
            link_error(
                ResolveCode::WrongSelection,
                "prepared member has no operation",
            )
        })?;
        let binding = operation
            .binding()
            .ok_or_else(|| link_error(ResolveCode::MissingBinding, operation.operation()))?;
        let Invocation::Call(original_source, original_resolved) = prepared.invocation() else {
            return Err(link_error(
                ResolveCode::WrongSelection,
                operation.operation(),
            ));
        };
        ensure_snapshot_identity(*original_source, source, operation.operation())?;

        let original = program.original();
        let occurrence = RequirementOccurrence {
            node_id: original.node().clone(),
            role: original.site().role.clone(),
            ordinal: original.site().ordinal,
        };
        let selected_link = RuleFunctionLink {
            bound: link.bound,
            user_crate: source.directory(),
        };
        let resolved = selected_link.resolve_for_occurrence(
            original.package(),
            &occurrence,
            facts,
            bounds,
            storage,
        )?;
        if resolved.model_operation != operation.operation()
            || !resolved
                .function
                .iter()
                .map(String::as_str)
                .eq(binding.function.iter().map(AsRef::<str>::as_ref))
        {
            return Err(link_error(
                ResolveCode::WrongSelection,
                operation.operation(),
            ));
        }
        if let Err(error) =
            refuse_generic_arguments(original_resolved.args().len(), operation.operation())
        {
            return Err(error);
        }
        let Some(expected_module_len) = resolved.function.len().checked_sub(1) else {
            return Err(link_error(
                ResolveCode::WrongSelection,
                operation.operation(),
            ));
        };
        let expected_module = &resolved.function[..expected_module_len];
        ensure_resolver_projection(
            original_resolved.item(),
            &resolved.function,
            original_resolved.module(),
            expected_module,
            std::ptr::eq(original_resolved.frame(), binding),
            original_resolved.abi() == &resolved,
            operation.operation(),
        )?;
        let obligation = ObligationIdentity::from_claim_occurrence(&link.bound.item)
            .map_err(|_| link_error(ResolveCode::WrongSelection, operation.operation()))?;
        let adapter = original_resolved.adapter();
        let closure = original_resolved.closure();
        let loan = CheckedResolverLoan {
            program: program.id(),
            operation,
            job: prepared.job(),
            selected: link.bound,
            obligation,
            source,
            original_invocation: prepared.invocation(),
            resolved,
            adapter,
            closure,
            effects: prepared.effects(),
        };
        Ok(Self {
            loan,
            encodings: program.laws().iter().map(|_| Encoding::Exact).collect(),
            layout: Box::new([]),
            unwind: Box::new([]),
            lemmas: program.dependencies().to_vec().into_boxed_slice(),
        })
    }

    /// Resolver loan retained by this physical plan.
    pub const fn loan(&self) -> &CheckedResolverLoan<'member, 'program, Job> {
        &self.loan
    }
    /// Exact original job borrowed by the prepared FSL member.
    pub const fn job(&self) -> &'member Job {
        self.loan.job
    }
}

fn refuse_generic_arguments(count: usize, operation: &str) -> Result<(), ResolveError> {
    if count == 0 {
        Ok(())
    } else {
        Err(link_error(
            ResolveCode::UnsupportedGenericInstantiation,
            operation,
        ))
    }
}

fn ensure_snapshot_identity<Snapshot>(
    original: &Snapshot,
    expected: &Snapshot,
    operation: &str,
) -> Result<(), ResolveError> {
    if std::ptr::eq(original, expected) {
        Ok(())
    } else {
        Err(link_error(ResolveCode::WrongSelection, operation))
    }
}

fn ensure_resolver_projection(
    original_item: &[String],
    expected_item: &[String],
    original_module: &[String],
    expected_module: &[String],
    frame_matches: bool,
    abi_matches: bool,
    operation: &str,
) -> Result<(), ResolveError> {
    if original_item == expected_item
        && original_module == expected_module
        && frame_matches
        && abi_matches
    {
        Ok(())
    } else {
        Err(link_error(ResolveCode::WrongSelection, operation))
    }
}

impl<'member, 'program, Job> PhysicalPlan for PreparedResolverPlan<'member, 'program, Job> {
    type Source = Job;
    type Agreement = ();
    type Invocation = CheckedResolverLoan<'member, 'program, Job>;

    fn program(&self) -> ProgramId {
        self.loan.program
    }
    fn backend(&self) -> fsl_proof_ir::inventory::ProofTool {
        fsl_proof_ir::inventory::ProofTool::Kani
    }
    fn invocation(&self) -> Option<(CheckedOperation<'_>, &Self::Invocation)> {
        Some((self.loan.operation, &self.loan))
    }
    fn encodings(&self) -> &[Encoding<'_, Self::Agreement>] {
        &self.encodings
    }
    fn layout(&self) -> &[Representation] {
        &self.layout
    }
    fn unwind(&self) -> &[BoundId] {
        &self.unwind
    }
    fn lemmas(&self) -> &[Receipt] {
        &self.lemmas
    }
}

/// Kani resolver output consumed only from FSL-admitted physical material.
#[derive(Debug)]
pub struct ResolvedFunctionEmitter<'member, 'program, Job>(
    std::marker::PhantomData<&'member PreparedResolverPlan<'member, 'program, Job>>,
);

impl<'member, 'program, Job> ResolvedFunctionEmitter<'member, 'program, Job> {
    /// Create the emitter for a matching prepared resolver plan.
    pub const fn new() -> Self {
        Self(std::marker::PhantomData)
    }
}

impl<'member, 'program, Job> Emit for ResolvedFunctionEmitter<'member, 'program, Job> {
    type Out = ResolverProjection;
    type Plan = PreparedResolverPlan<'member, 'program, Job>;

    fn emit<'a>(
        &mut self,
        material: &Material<'_, 'a, Self::Plan>,
    ) -> Result<Self::Out, Diagnostic<'a>> {
        let plan = material.plan();
        if !material_matches_plan(
            material.source(),
            plan.job(),
            material.program().id(),
            plan.loan.program,
        ) {
            return Err(Diagnostic::at(
                DiagnosticCode::ForeignOwner,
                material.program().original(),
            ));
        }
        Ok(ResolverProjection {
            resolved: plan.loan.resolved.clone(),
            adapter: plan.loan.adapter,
            closure: plan.loan.closure,
        })
    }
}

fn material_matches_plan<Source, Id: PartialEq>(
    material_source: &Source,
    plan_source: &Source,
    material_program: Id,
    plan_program: Id,
) -> bool {
    std::ptr::eq(material_source, plan_source) && material_program == plan_program
}

/// A source-resolver projection that is explicitly not compiler evidence.
#[derive(Clone, Debug)]
pub struct ResolverProjection {
    resolved: ResolvedFunction,
    adapter: [u8; 32],
    closure: [u8; 32],
}

impl ResolverProjection {
    /// Source-level Rust item and ABI projection.
    pub const fn resolved(&self) -> &ResolvedFunction {
        &self.resolved
    }

    /// FSL's projected adapter identifier, retained without asserting it.
    pub const fn adapter_digest(&self) -> [u8; 32] {
        self.adapter
    }

    /// FSL's projected closure identifier, retained without asserting it.
    pub const fn closure_digest(&self) -> [u8; 32] {
        self.closure
    }

    /// Whether compiler-backed expansion and dependency closure evidence exists.
    pub const fn compiler_capture_verified(&self) -> bool {
        false
    }
}

#[cfg(test)]
mod tests {
    use super::{
        ensure_resolver_projection, ensure_snapshot_identity, material_matches_plan,
        refuse_generic_arguments,
    };
    use filament_codegen_rule_function::ResolveCode;
    use ix_trace_rs::trace;

    #[test]
    #[trace("FSpec-FR-451-AC-1")]
    fn generic_invocation_arguments_are_named_refusals() {
        assert!(refuse_generic_arguments(0, "claim").is_ok());
        let error = refuse_generic_arguments(1, "claim").unwrap_err();
        assert_eq!(error.code, ResolveCode::UnsupportedGenericInstantiation);
        assert_eq!(error.element, "claim");
    }

    #[test]
    #[trace("FSpec-FR-451-AC-1")]
    fn resolver_projection_rejects_wrong_item_module_frame_and_abi() {
        let item = vec!["crate".to_owned(), "subject".to_owned()];
        let module = vec!["crate".to_owned()];
        assert!(
            ensure_resolver_projection(&item, &item, &module, &module, true, true, "call").is_ok()
        );
        assert!(
            ensure_resolver_projection(&[], &item, &module, &module, true, true, "call").is_err()
        );
        assert!(
            ensure_resolver_projection(&item, &item, &[], &module, true, true, "call").is_err()
        );
        assert!(
            ensure_resolver_projection(&item, &item, &module, &module, false, true, "call")
                .is_err()
        );
        assert!(
            ensure_resolver_projection(&item, &item, &module, &module, true, false, "call")
                .is_err()
        );
    }

    #[test]
    #[trace("FSpec-FR-451-AC-1")]
    fn resolver_projection_rejects_foreign_snapshot_even_when_bytes_match() {
        let original = String::from("same source");
        let foreign = String::from("same source");
        assert!(ensure_snapshot_identity(&original, &original, "call").is_ok());
        assert!(ensure_snapshot_identity(&original, &foreign, "call").is_err());
    }

    #[test]
    #[trace("FSpec-FR-840-AC-6", "FSpec-FR-451-AC-1")]
    fn emitter_owner_check_rejects_foreign_job_and_program() {
        let first_job = String::from("original job");
        let same_job = &first_job;
        let foreign_job = String::from("lookalike job");

        assert!(material_matches_plan(same_job, &first_job, 7_u8, 7_u8));
        assert!(!material_matches_plan(&foreign_job, &first_job, 7_u8, 7_u8));
        assert!(!material_matches_plan(&first_job, &first_job, 8_u8, 7_u8));
    }
}
