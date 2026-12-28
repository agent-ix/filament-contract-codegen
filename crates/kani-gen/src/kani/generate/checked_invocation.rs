// SPDX-License-Identifier: AGPL-3.0-or-later
//! Qualification of the resolver loan over an FSL prepared member.

use filament_codegen_rule_function::{RangeFacts, ResolveCode, ResolveError, ResolvedFunction};
use filament_codegen_user_source::UserSourceSnapshot;
use filament_exact::{Bounds, StorageBudget};
use fsl_package::{BoundItem, ObligationIdentity};
use fsl_proof_ir::term::{
    BoundId, CheckedOperation, Diagnostic, DiagnosticCode, EffectSet, Emit, Encoding, Invocation,
    Material, PhysicalPlan, PreparedMember, ProgramId, Receipt, Representation,
};
use ix_trace_rs::implements;

use super::rule_function::{link_error, RuleFunctionLink};
use crate::core::requirement::RequirementOccurrence;

mod compiler_receipt;

pub use compiler_receipt::{CompilerReceipt, CompilerReceiptError};

/// Immutable resolver custody for one checked call in one proof program.
///
/// The compiler receipt is associated with the exact selected source and Rust item.
#[derive(Debug)]
pub struct CheckedResolverLoan<'member, 'program, Job> {
    program: ProgramId,
    operation: CheckedOperation<'program>,
    job: &'member Job,
    selected: &'member BoundItem,
    obligation: ObligationIdentity,
    source: &'member UserSourceSnapshot,
    compiler: &'member CompilerReceipt<'member>,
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
    /// Checked compiler and erasure evidence for the selected Rust implementation.
    pub const fn compiler_receipt(&self) -> &'member CompilerReceipt<'member> {
        self.compiler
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
    #[implements("FSpec-FR-451-AC-1", "FR-059-AC-14")]
    pub fn resolve(
        prepared: &'member PreparedMember<'program, Job, UserSourceSnapshot, ResolvedFunction>,
        link: RuleFunctionLink<'member>,
        compiler: &'member CompilerReceipt<'member>,
        facts: &RangeFacts,
        bounds: &Bounds,
        storage: &StorageBudget,
    ) -> Result<Self, ResolveError> {
        let source = compiler.captures().ordinary_source();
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
        if !compiler.names(original_resolved.item()) {
            return Err(link_error(
                ResolveCode::WrongSelection,
                operation.operation(),
            ));
        }
        compiler
            .verify_sources()
            .map_err(|error| link_error(ResolveCode::SourceRead, error.to_string()))?;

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
        let resolved = selected_link.resolve_expansion_for_occurrence(
            original.package(),
            &occurrence,
            compiler.captures().ordinary().expanded(),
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
        let original_function = original_resolved.abi();
        ensure_resolver_projection(
            original_resolved.item(),
            &resolved.function,
            original_resolved.module(),
            expected_module,
            std::ptr::eq(original_resolved.frame(), binding),
            original_function.abi() == resolved.abi(),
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
            compiler,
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
    type Out = ResolverProjection<'member>;
    type Plan = PreparedResolverPlan<'member, 'program, Job>;

    #[implements("FR-059-AC-14")]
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
        ) || plan.loan.compiler.verify_sources().is_err()
        {
            return Err(Diagnostic::at(
                DiagnosticCode::ForeignOwner,
                material.program().original(),
            ));
        }
        Ok(ResolverProjection {
            resolved: plan.loan.resolved.clone(),
            compiler: plan.loan.compiler,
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

/// A resolved function with the compiler receipt for its sealed Rust implementation.
#[derive(Clone, Debug)]
pub struct ResolverProjection<'member> {
    resolved: ResolvedFunction,
    compiler: &'member CompilerReceipt<'member>,
    adapter: [u8; 32],
    closure: [u8; 32],
}

impl<'member> ResolverProjection<'member> {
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

    /// The compiler-backed expansion and dependency evidence for this function.
    pub const fn compiler_receipt(&self) -> &'member CompilerReceipt<'member> {
        self.compiler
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

#[cfg(test)]
#[path = "../../../../../tests/state_frame_support/bound_link.rs"]
mod bound_link;
#[cfg(test)]
#[path = "../../../../../tests/state_frame_support/model.rs"]
#[allow(dead_code)]
mod model;
#[cfg(test)]
#[path = "../../../../../tests/state_frame_support/native_twin.rs"]
#[allow(dead_code)]
mod native_twin;

#[cfg(test)]
mod prepared_path_tests {
    mod capture_fixture;

    use super::PreparedResolverPlan;
    use super::{bound_link, native_twin};
    use crate::kani::generate::rule_function::RuleFunctionLink;
    use capture_fixture::{capture, package, selection, DEPENDENCY, MODULE};
    use filament_codegen_rule_function::{RangeFacts, ResolvedFunction};
    use filament_codegen_user_source::UserSourceSnapshot;
    use filament_contract_model::SelectedExactIdentities;
    use filament_contract_model::{CheckedOccurrenceRole, RequirementRecord};
    use filament_exact::{
        Bounds as ExecutionBounds, Cancel, StorageBudget, StorageClass, ValueType,
    };
    use fsl_proof_ir::rule::RuleKind;
    use fsl_proof_ir::shape::{Declarations, Nominal, ReferenceDomain};
    use fsl_proof_ir::term::{
        prepare_member, Bounds, Emit, Invocation, MemberOrigin, MemberSource, Occurrence, Phase,
        PhysicalPlan, ReadSite, Resolved,
    };
    use ix_trace_rs::trace;

    struct FixtureTypes {
        identities: SelectedExactIdentities,
    }

    impl<'a> Declarations<'a> for FixtureTypes {
        fn exact_identities(&self) -> &SelectedExactIdentities {
            &self.identities
        }

        fn nominal(&self, _: &filament_exact::NodeKey) -> Option<Nominal<'a>> {
            None
        }

        fn reference(
            &self,
            _: fsl_proof_ir::shape::DomainSite<'_, 'a>,
        ) -> Result<Option<ReferenceDomain<'a>>, fsl_proof_ir::term::ProofRefusal<'a>> {
            Ok(None)
        }

        fn population(
            &self,
            _: fsl_proof_ir::shape::DomainSite<'_, 'a>,
        ) -> Result<
            Option<(&'a ValueType, &'a filament_exact::PopulationId)>,
            fsl_proof_ir::term::ProofRefusal<'a>,
        > {
            Ok(None)
        }
    }

    struct FixtureMember<'a> {
        occurrence: Occurrence<'a>,
        requirement: &'a filament_contract_model::RequirementItemRow,
        types: &'a FixtureTypes,
        bounds: Bounds,
        reads: Vec<ReadSite<'a>>,
        invocation: Invocation<'a, UserSourceSnapshot, ResolvedFunction>,
    }

    impl<'a> MemberSource<'a, UserSourceSnapshot, ResolvedFunction> for FixtureMember<'a> {
        type Declarations = FixtureTypes;

        fn declarations(&self) -> &FixtureTypes {
            self.types
        }
        fn selection(&self) -> Option<MemberOrigin<'a>> {
            Some(MemberOrigin::Requirement(self.requirement))
        }
        fn original(&self) -> Occurrence<'a> {
            self.occurrence
        }
        fn kind(&self) -> RuleKind {
            RuleKind::Postcondition
        }
        fn bounds(&self) -> &Bounds {
            &self.bounds
        }
        fn reads(&self) -> &[ReadSite<'a>] {
            &self.reads
        }
        fn invocation(&self) -> &Invocation<'a, UserSourceSnapshot, ResolvedFunction> {
            &self.invocation
        }
    }

    fn execution() -> (ExecutionBounds, StorageBudget) {
        let bounds = ExecutionBounds::new(crate::kani::abi::SCALAR_HARNESS_LIMITS, Cancel::new());
        let storage = StorageBudget::new(StorageClass::Workspace, 32_000_000);
        (bounds, storage)
    }

    fn relation(twin: &native_twin::Twin) -> String {
        format!(
            "profile link = \"filament.model.complete/v1\";\n\
             abstraction Bindings using link {{\n\
             type Bank::Account to \"wallet::Account\" {{ balance to \"balance\"{}; audit to \"audit\"{}; }};\n\
             population Bank::accounts to \"accounts\";\n\
             operation Bank::Account::deposit to \"wallet::Account::deposit\" receiver \"self\" ();\n\
             }}\n",
            twin.integer_field_view("balance"),
            twin.integer_field_view("audit"),
        )
    }

    #[test]
    #[trace("FR-059-AC-14")]
    fn resolver_compares_abi_across_distinct_source_projections() {
        let twin = native_twin::Twin::new();
        let source = package(MODULE, Some(DEPENDENCY));
        let link = bound_link::link_for(
            &twin,
            "BalanceNeverDrops",
            &relation(&twin),
            source.directory(),
        );
        let (execution, storage) = execution();
        let facts = RangeFacts::default();
        let authored = link
            .as_link()
            .resolve(&facts, &execution, &storage)
            .unwrap();
        let expanded = format!(
            "pub mod wallet {{\n{}\n}}",
            MODULE.replace("operation!()", "increase()")
        );
        let mut expanded = filament_codegen_rule_function::resolve_expanded(
            &link.bound,
            &expanded,
            &facts,
            &execution,
            &storage,
        )
        .unwrap();
        assert_ne!(authored.source, expanded.source);
        assert_ne!(authored.body_span, expanded.body_span);
        assert_eq!(authored.abi(), expanded.abi());
        expanded.mutable_receiver = false;
        assert_ne!(authored.abi(), expanded.abi());
    }

    #[test]
    #[trace(
        "FSpec-FR-451-AC-1",
        "FSpec-FR-840-AC-6",
        "FR-059-AC-12",
        "FR-059-AC-13",
        "FR-059-AC-14"
    )]
    fn prepared_call_resolves_materializes_and_emits_from_the_original_job() {
        let twin = native_twin::Twin::new();
        let source = package(MODULE, Some(DEPENDENCY));
        let erased = package(MODULE, Some(DEPENDENCY));
        assert!(!std::ptr::eq(&source, &erased));
        assert_eq!(source.digest(), erased.digest());
        let compilation = capture(&source, &erased).unwrap();
        let compiler = super::CompilerReceipt::compare(&compilation, &selection()).unwrap();
        assert!(compiler.item_identity().ends_with("::deposit"));
        assert!(compiler
            .captures()
            .ordinary()
            .expanded()
            .contains("::core::clone::Clone"));
        assert!(!compiler.captures().ordinary().expanded().contains("99"));
        let relation = relation(&twin);
        let linked_twin = native_twin::Twin::new().with_abstraction_source(&relation);
        let (package, clause_node) = linked_twin.emitted_package("BalanceNeverDrops");
        let owned = bound_link::link_for(&twin, "BalanceNeverDrops", &relation, source.directory());
        let link = RuleFunctionLink {
            bound: &owned.bound,
            user_crate: source.directory(),
        };
        let (requirement, occurrence) = package
            .requirement_items()
            .iter()
            .find_map(|row| {
                let occurrence = Occurrence::from_checked(&package, &row.claim, &row.occurrence)?;
                (row.occurrence.role == CheckedOccurrenceRole::Claim
                    && row.claim == clause_node
                    && matches!(row.record, Some(RequirementRecord::OperationContract(_))))
                .then_some((row, occurrence))
            })
            .expect("the checked postcondition occurrence");
        let frame = package
            .resolved_graph()
            .nodes
            .iter()
            .find_map(|node| match &node.body {
                filament_contract_model::CheckedTerm::AbstractionRelation { frames, .. } => frames
                    .iter()
                    .find(|frame| frame.operation.as_ref() == "deposit"),
                _ => None,
            })
            .expect("the checked operation frame");
        let original = occurrence.original();
        let filament_contract_model::CheckedTerm::Application { arguments, .. } = &original.body
        else {
            panic!("postcondition application")
        };
        let condition = arguments.last().expect("postcondition condition");
        let facts = RangeFacts::default();
        let (execution, storage) = execution();
        let requirement_occurrence = crate::core::requirement::RequirementOccurrence {
            node_id: occurrence.node().clone(),
            role: occurrence.site().role.clone(),
            ordinal: occurrence.site().ordinal,
        };
        let authored = link
            .resolve_for_occurrence(
                &package,
                &requirement_occurrence,
                &facts,
                &execution,
                &storage,
            )
            .unwrap();
        let item = authored.function.clone();
        let module = &item[..item.len() - 1];
        let empty_args = [];
        let invocation = Invocation::Call(
            &source,
            Resolved::project(
                &item,
                module,
                &empty_args,
                &authored,
                frame,
                [0; 32],
                [0; 32],
            ),
        );
        let types = FixtureTypes {
            identities: SelectedExactIdentities::default(),
        };
        let value_type = ValueType::Boolean;
        let member = FixtureMember {
            occurrence,
            requirement,
            types: &types,
            bounds: Bounds::admit(Box::new([]), Box::new([]), 0, None).unwrap(),
            reads: vec![ReadSite::project(
                occurrence,
                Phase::Result,
                0,
                condition,
                &value_type,
            )],
            invocation,
        };
        let prepared = prepare_member(&member, &execution, &storage).unwrap();
        let decoy = super::CompilerReceipt::compare(
            &compilation,
            &[
                "wallet".to_owned(),
                "Decoy".to_owned(),
                "deposit".to_owned(),
            ],
        )
        .unwrap();
        assert!(matches!(
            PreparedResolverPlan::resolve(&prepared, link, &decoy, &facts, &execution, &storage),
            Err(filament_codegen_rule_function::ResolveError {
                code: filament_codegen_rule_function::ResolveCode::WrongSelection,
                ..
            })
        ));
        let plan =
            PreparedResolverPlan::resolve(&prepared, link, &compiler, &facts, &execution, &storage)
                .unwrap();
        assert_eq!(plan.loan().operation().operation(), "deposit");
        let material = prepared.material(plan).unwrap();
        let mut emitter = super::ResolvedFunctionEmitter::new();
        let projection = emitter.emit(&material).unwrap();
        assert_eq!(projection.resolved().function, item);
        assert_ne!(projection.resolved().source, authored.source);
        assert_ne!(projection.resolved().body_span, authored.body_span);
        assert_eq!(projection.resolved().abi(), authored.abi());
        assert!(std::ptr::eq(projection.compiler_receipt(), &compiler));
        assert_eq!(
            material.plan().invocation().unwrap().0.operation(),
            "deposit"
        );
    }
}
