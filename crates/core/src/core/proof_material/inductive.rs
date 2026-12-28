// SPDX-License-Identifier: AGPL-3.0-or-later
//! Bind mathematical representations to an original checked proof member.

use std::{marker::PhantomData, mem::size_of};

use filament_exact::{length_amount, StorageLease};
use fsl_proof_ir::{
    inventory::ProofTool,
    term::{
        BoundId, CheckedOperation, Diagnostic, DiagnosticCode, Encoding, PhysicalPlan,
        PreparedMember, ProgramId, Receipt, Representation, RepresentationValidity, Slot,
    },
};
use ix_trace_rs::implements;

use super::{
    capacity_stop, site_definitions, with_capacity, with_slot, Invocation, InvocationLoan, Material,
    MaterialError, MemberSource,
};

/// The syntax families that retain declared mathematical shapes.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum InductiveBackend {
    /// A universal Rust verification plan with its original invocation, when required.
    Verus,
    /// A model proof plan with no Rust invocation.
    Lean,
}

/// The original checked sites and laws represented as Exact values for induction.
/// Each site uses its typed value slot. The sealed program owns the corresponding
/// shape graph, including mathematical sizes, recursion and original observations.
pub struct InductiveMaterial<'program, 'source, Job, Snapshot, Abi> {
    program: ProgramId,
    backend: InductiveBackend,
    invocation: Option<(
        CheckedOperation<'source>,
        InvocationLoan<'source, Snapshot, Abi>,
    )>,
    layout: Vec<Representation>,
    encodings: Vec<Encoding<'source, ()>>,
    lemmas: &'program [Receipt],
    _source: PhantomData<fn() -> Job>,
    _lease: StorageLease,
}

impl<'program, 'source, Job, Snapshot, Abi> InductiveMaterial<'program, 'source, Job, Snapshot, Abi>
where
    Job: MemberSource<'source, Snapshot, Abi>,
{
    /// Retain each checked site's original domain and evidence under its execution owners.
    #[implements("FR-060-AC-1", "FR-060-AC-4", "FR-060-AC-5")]
    pub fn admit(
        member: &'program PreparedMember<'source, Job, Snapshot, Abi>,
        backend: InductiveBackend,
    ) -> Result<Material<'program, 'source, Self>, MaterialError<'source>> {
        let program = member.program();
        let invalid = || Diagnostic::at(DiagnosticCode::InvalidProgram, program.original());
        let (bounds, storage) = member.job().execution_scope().ok_or_else(invalid)?;
        bounds.poll()?;
        let invocation = match (backend, member.operation(), member.invocation()) {
            (InductiveBackend::Lean, _, _)
            | (InductiveBackend::Verus, None, Invocation::InputsOnly) => None,
            (InductiveBackend::Verus, Some(operation), Invocation::Call(snapshot, resolved)) => {
                Some((
                    operation,
                    InvocationLoan {
                        snapshot: *snapshot,
                        abi: resolved.abi(),
                    },
                ))
            }
            _ => return Err(invalid().into()),
        };
        let sites = program.read_site_ids();
        let law_count = program.laws().len();
        let site_bytes = sites
            .len()
            .checked_mul(size_of::<Representation>() + size_of::<Slot>())
            .ok_or_else(capacity_stop)?;
        let law_bytes = law_count
            .checked_mul(size_of::<Encoding<'_, ()>>())
            .ok_or_else(capacity_stop)?;
        let bytes = site_bytes
            .checked_add(law_bytes)
            .ok_or_else(capacity_stop)?;
        let lease = storage.reserve(length_amount(bytes))?;
        let mut layout = with_capacity(sites.len())?;
        let (outputs, _outputs_lease) = site_definitions(program, bounds, storage)?;
        for &site in sites {
            bounds.poll()?;
            let slot = outputs[site.ordinal() as usize]
                .slot
                .ok_or_else(|| Diagnostic::at(DiagnosticCode::MissingMember, program.original()))?;
            layout.push(program.representation(
                site,
                with_slot(slot)?,
                RepresentationValidity::ExactDomain,
            )?);
        }
        let mut encodings = with_capacity(law_count)?;
        for _ in program.laws() {
            bounds.poll()?;
            encodings.push(Encoding::Exact);
        }
        bounds.poll()?;
        member
            .material(Self {
                program: program.id(),
                backend,
                invocation,
                layout,
                encodings,
                lemmas: program.dependencies(),
                _source: PhantomData,
                _lease: lease,
            })
            .map_err(Into::into)
    }
}

impl<'source, Job, Snapshot, Abi> PhysicalPlan
    for InductiveMaterial<'_, 'source, Job, Snapshot, Abi>
{
    type Source = Job;
    type Agreement = ();
    type Invocation = InvocationLoan<'source, Snapshot, Abi>;

    fn program(&self) -> ProgramId {
        self.program
    }

    fn backend(&self) -> ProofTool {
        match self.backend {
            InductiveBackend::Verus => ProofTool::Verus,
            InductiveBackend::Lean => ProofTool::Lean,
        }
    }

    fn invocation(&self) -> Option<(CheckedOperation<'_>, &Self::Invocation)> {
        self.invocation
            .as_ref()
            .map(|(operation, loan)| (*operation, loan))
    }

    fn encodings(&self) -> &[Encoding<'_, Self::Agreement>] {
        &self.encodings
    }

    fn layout(&self) -> &[Representation] {
        &self.layout
    }

    fn unwind(&self) -> &[BoundId] {
        &[]
    }

    fn lemmas(&self) -> &[Receipt] {
        self.lemmas
    }
}
