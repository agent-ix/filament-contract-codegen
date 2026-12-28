// SPDX-License-Identifier: AGPL-3.0-or-later
//! Bind a checked FSL member's source sites to Codegen's indexed Rust ABI.

use std::{cmp::Ordering, fmt::Write as _, marker::PhantomData, mem::size_of, ops::Range};

use filament_contract_model::{ExactTypeProjection, ExactTypeProjectionBoundedError};
use filament_exact::{
    Bounds, Decimal, EnumMember, IeeeValue, IeeeWidth, Integer, Needed, PhysicalStop, Quantity,
    QuantityCarrier, Rational, Stop, StorageBudget, StorageLease, Timestamp, Uuid, Value,
    ValueType,
};
use fsl_package_read::{ProofPopulationScope, ProofPopulationSnapshot};
use fsl_proof_ir::{
    inventory::ProofTool,
    shape::{Declarations, QuantityDomain, ScalarLaw, Shape},
    term::{
        original_reads, prepare_member, BoundId, Bounds as ProofBounds, CheckedOperation,
        Diagnostic, DiagnosticCode, Encoding, Op, Phase, PhysicalPlan, PreparedMember, Program,
        ProgramId, ReadBinding, ReadCondition, ReadSite, Receipt, Representation,
        RepresentationValidity, SiteInstruction, Slot,
    },
    transport::{self, TransportError},
};
pub use fsl_proof_ir::{
    rule::RuleKind,
    term::{
        original_operation, Invocation, Material, MemberOrigin, MemberSource, Occurrence,
        ProofRefusal, Resolved, SiteId,
    },
};
use ix_trace_rs::implements;

use super::physical_layout::{Domain, Lane, LayoutError, Primitive, Signed128, Word};

mod clock;
mod decode;
mod finite;
mod integer_offset;
mod json_arena;
mod native;
mod observe;
mod population;
mod population_links;
mod population_references;
mod population_replay;
mod quantity;
mod scalar_inputs;
mod source_nominals;
#[cfg(test)]
mod tests;
use finite::SitePurpose;
pub use finite::{FiniteLayout, NodeLayout};
pub use integer_offset::IntegerOffset;
pub use json_arena::{JsonArena, JsonTag};
pub use population_replay::{PopulationReplayError, PopulationSiteWords};
pub use scalar_inputs::{
    function_scalar_inputs, ClauseInputs, FixedScaleDecimalInput, ScalarInputFailure,
};
pub use source_nominals::{SourceNominalBindings, SourceNominalViews, SourceNominals};

/// A preparation, layout or replay refusal at the original checked site.
#[derive(Debug)]
pub enum MaterialError<'a> {
    Proof(ProofRefusal<'a>),
    Layout(LayoutError),
    SiteLayout {
        site: SiteId,
        cause: LayoutError,
    },
    Transport(TransportError),
    UnsupportedSite(SiteId),
    RequiresReferenceDomain(SiteId),
    RequiresPopulationCandidate(SiteId),
    NoncanonicalSite(SiteId),
    EmitSite(SiteId),
    RequiresBound(SiteId),
    Projection {
        original: Occurrence<'a>,
        cause: ExactTypeProjectionBoundedError,
    },
}

/// An original proof selection and its already admitted source resolver loan.
pub struct SourceSelection<'a, Snapshot, Abi> {
    pub origin: MemberOrigin<'a>,
    pub original: Occurrence<'a>,
    pub rule: RuleKind,
    pub scope: &'a ProofBounds,
    pub invocation: &'a Invocation<'a, Snapshot, Abi>,
}

struct ProjectedRead<'a> {
    origin: ReadOrigin<'a>,
    domain: ReadDomain,
}

enum ReadOrigin<'a> {
    Binding(ReadBinding<'a>),
    Condition(ReadCondition<'a>),
}

enum ReadDomain {
    Exact(ExactTypeProjection),
    NamedPopulation(ValueType),
}

impl ReadDomain {
    fn value_type(&self) -> &ValueType {
        match self {
            Self::Exact(projection) => projection.value_type(),
            Self::NamedPopulation(domain) => domain,
        }
    }
}

/// Owns type projections of the exact read census the FSL producer expects.
pub struct SourceReadTypes<'a, Decls, Snapshot, Abi> {
    selection: SourceSelection<'a, Snapshot, Abi>,
    declarations: &'a Decls,
    bounds: &'a Bounds,
    storage: &'a StorageBudget,
    types: Vec<ProjectedRead<'a>>,
    _lease: StorageLease,
}

impl<'a, Decls: Declarations<'a>, Snapshot, Abi> SourceReadTypes<'a, Decls, Snapshot, Abi> {
    /// Obtain source-owned domains in original read order before sealing the proof member.
    #[implements("FR-060-AC-1", "FR-060-AC-5")]
    pub fn project(
        selection: SourceSelection<'a, Snapshot, Abi>,
        declarations: &'a Decls,
        bounds: &'a Bounds,
        storage: &'a StorageBudget,
    ) -> Result<Self, MaterialError<'a>> {
        let census = original_reads(
            selection.origin,
            selection.rule,
            selection.original,
            selection.invocation,
            bounds,
            storage,
        )
        .map_err(MaterialError::Proof)?;
        let mut count = 1usize;
        for _ in census.bindings() {
            bounds.poll()?;
            count = count.checked_add(1).ok_or_else(capacity_stop)?;
        }
        let (mut types, lease) = funded_capacity(count, storage)?;

        let package = selection.original.package();
        let project = |occurrence, type_subject| {
            package
                .project_exact_type_bounded(
                    type_subject,
                    declarations.exact_identities(),
                    bounds,
                    storage,
                )
                .map_err(|cause| match cause {
                    ExactTypeProjectionBoundedError::Stopped(stop) => MaterialError::from(stop),
                    cause => MaterialError::Projection {
                        original: occurrence,
                        cause,
                    },
                })
        };
        for binding in census.bindings() {
            bounds.poll()?;
            let domain = match binding.population_domain() {
                Some(domain) => ReadDomain::NamedPopulation(domain),
                None => ReadDomain::Exact(project(binding.original(), binding.target())?),
            };
            types.push(ProjectedRead {
                origin: ReadOrigin::Binding(binding),
                domain,
            });
        }
        let condition = census.condition();
        types.push(ProjectedRead {
            domain: ReadDomain::Exact(project(condition.original(), condition.type_subject())?),
            origin: ReadOrigin::Condition(condition),
        });
        Ok(Self {
            selection,
            declarations,
            bounds,
            storage,
            types,
            _lease: lease,
        })
    }

    /// Retain the checked positions together with borrows of their real type projections.
    pub fn member(&self) -> Result<CheckedSource<'_, Decls, Snapshot, Abi>, MaterialError<'_>> {
        self.bounds.poll()?;
        let (mut reads, lease) = funded_capacity(self.types.len(), self.storage)?;
        for read in &self.types {
            self.bounds.poll()?;
            let domain = read.domain.value_type();
            reads.push(match &read.origin {
                ReadOrigin::Binding(binding) => binding.project(domain)?,
                ReadOrigin::Condition(condition) => ReadSite::project(
                    condition.original(),
                    condition.phase(),
                    0,
                    condition.path(),
                    domain,
                ),
            });
        }
        Ok(CheckedSource {
            original: self.selection.original,
            origin: self.selection.origin,
            rule: self.selection.rule,
            scope: self.selection.scope,
            invocation: self.selection.invocation,
            declarations: self.declarations,
            bounds: self.bounds,
            storage: self.storage,
            reads,
            _lease: lease,
        })
    }
}

/// An original Codegen package/source adapter for the FSL preparation path.
pub struct CheckedSource<'a, Decls, Snapshot, Abi> {
    original: Occurrence<'a>,
    origin: MemberOrigin<'a>,
    rule: RuleKind,
    scope: &'a ProofBounds,
    invocation: &'a Invocation<'a, Snapshot, Abi>,
    declarations: &'a Decls,
    bounds: &'a Bounds,
    storage: &'a StorageBudget,
    reads: Vec<ReadSite<'a>>,
    _lease: StorageLease,
}

impl<'a, Decls: Declarations<'a>, Snapshot, Abi> MemberSource<'a, Snapshot, Abi>
    for CheckedSource<'a, Decls, Snapshot, Abi>
{
    type Declarations = Decls;

    fn original(&self) -> Occurrence<'a> {
        self.original
    }
    fn selection(&self) -> Option<MemberOrigin<'a>> {
        Some(self.origin)
    }
    fn declarations(&self) -> &Decls {
        self.declarations
    }
    fn execution_scope(&self) -> Option<(&'a Bounds, &'a StorageBudget)> {
        Some((self.bounds, self.storage))
    }
    fn kind(&self) -> RuleKind {
        self.rule
    }
    fn bounds(&self) -> &ProofBounds {
        self.scope
    }
    fn reads(&self) -> &[ReadSite<'a>] {
        &self.reads
    }
    fn invocation(&self) -> &Invocation<'a, Snapshot, Abi> {
        self.invocation
    }
}

impl From<Stop> for MaterialError<'_> {
    fn from(stop: Stop) -> Self {
        Self::Proof(ProofRefusal::Stopped(stop))
    }
}

impl From<LayoutError> for MaterialError<'_> {
    fn from(error: LayoutError) -> Self {
        Self::Layout(error)
    }
}

impl<'a> From<Diagnostic<'a>> for MaterialError<'a> {
    fn from(error: Diagnostic<'a>) -> Self {
        Self::Proof(ProofRefusal::Admission(error))
    }
}

/// Prepare original package/source data through the FSL owner. Its returned member is
/// the only input to Codegen layout.
pub fn prepare<'a, Job: MemberSource<'a, Snapshot, Abi>, Snapshot, Abi>(
    source: &'a Job,
    bounds: &'a Bounds,
    storage: &'a StorageBudget,
) -> Result<PreparedMember<'a, Job, Snapshot, Abi>, MaterialError<'a>> {
    prepare_member(source, bounds, storage).map_err(MaterialError::Proof)
}

/// The exact source resolver loan already bound to a prepared member.
pub struct InvocationLoan<'a, Snapshot, Abi> {
    snapshot: &'a Snapshot,
    abi: &'a Abi,
}

impl<'a, Snapshot, Abi> InvocationLoan<'a, Snapshot, Abi> {
    pub const fn snapshot(&self) -> &'a Snapshot {
        self.snapshot
    }

    pub const fn abi(&self) -> &'a Abi {
        self.abi
    }
}

/// Backend-owned exact Kani material. The physical and semantic site lists are aligned by
/// original sealed site identity. No unchecked material can enter this plan.
pub struct KaniMaterial<'program, 'a, Job, Snapshot, Abi> {
    program: &'program Program<'a>,
    invocation: Option<(CheckedOperation<'a>, InvocationLoan<'a, Snapshot, Abi>)>,
    representations: Vec<Representation>,
    sites: Vec<SiteLayout>,
    draw_words: usize,
    encodings: Vec<Encoding<'a, ()>>,
    unwind: Vec<BoundId>,
    _unwind_storage: StorageLease,
    bounds: &'a Bounds,
    storage: &'a StorageBudget,
    population: Option<ProofPopulationScope<'a>>,
    _source: PhantomData<fn() -> Job>,
    _lease: StorageLease,
}

/// The physical validity and draw range of one original site.
pub struct SiteLayout {
    pub physical: FiniteLayout,
    pub draw: Option<Range<usize>>,
}

impl<'a, Job, Snapshot, Abi> PhysicalPlan for KaniMaterial<'_, 'a, Job, Snapshot, Abi> {
    type Source = Job;
    type Agreement = ();
    type Invocation = InvocationLoan<'a, Snapshot, Abi>;

    fn program(&self) -> ProgramId {
        self.program.id()
    }

    fn backend(&self) -> ProofTool {
        ProofTool::Kani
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
        &self.representations
    }

    fn unwind(&self) -> &[BoundId] {
        &self.unwind
    }

    fn lemmas(&self) -> &[Receipt] {
        self.program.dependencies()
    }
}

impl<'program, 'a, Job, Snapshot, Abi> KaniMaterial<'program, 'a, Job, Snapshot, Abi>
where
    Job: MemberSource<'a, Snapshot, Abi>,
{
    /// Admit the original read site's semantic and physical slots in one pass.
    #[implements("FR-025-AC-24", "FR-060-AC-1", "FR-060-AC-5")]
    pub fn admit(
        member: &'program PreparedMember<'a, Job, Snapshot, Abi>,
    ) -> Result<Material<'program, 'a, Self>, MaterialError<'a>> {
        Self::admit_in_scope(member, None, false)
    }

    /// Admit value-clause proof draws at the checked fixed scales.
    ///
    /// Replay reifies each draw at its declared scale. The emitter must
    /// decline Decimal operations with no agreement on this representation.
    #[implements("FR-060-AC-6")]
    pub fn admit_fixed_scale_value_clause(
        member: &'program PreparedMember<'a, Job, Snapshot, Abi>,
    ) -> Result<Material<'program, 'a, Self>, MaterialError<'a>> {
        let program = member.program();
        if program.kind() != RuleKind::Value {
            return Err(Diagnostic::at(DiagnosticCode::MissingMember, program.original()).into());
        }
        Self::admit_in_scope(member, None, true)
    }

    /// Use declared relationship capacities from this member's original admitted observation.
    pub fn admit_observed(
        member: &'program PreparedMember<'a, Job, Snapshot, Abi>,
        scope: ProofPopulationScope<'a>,
    ) -> Result<Material<'program, 'a, Self>, MaterialError<'a>> {
        scope.execution().0.poll()?;
        if !scope.owns_program(member.program()) {
            return Err(
                Diagnostic::at(DiagnosticCode::ForeignOwner, member.program().original()).into(),
            );
        }
        Self::admit_in_scope(member, Some(scope), false)
    }

    fn admit_in_scope(
        member: &'program PreparedMember<'a, Job, Snapshot, Abi>,
        population: Option<ProofPopulationScope<'a>>,
        existing_clause_abi: bool,
    ) -> Result<Material<'program, 'a, Self>, MaterialError<'a>> {
        let program = member.program();
        let invalid = || Diagnostic::at(DiagnosticCode::InvalidProgram, program.original());
        let (bounds, storage) = member.job().execution_scope().ok_or_else(invalid)?;
        let site_count = program.indexed_sites().len();
        let law_count = program.laws().len();
        let capacity = || {
            Stop::Physical(PhysicalStop::Capacity {
                requested: Needed::Unrepresentable,
            })
        };
        let site_bytes = site_count
            .checked_mul(size_of::<Representation>() + size_of::<SiteLayout>() + size_of::<Slot>())
            .ok_or_else(capacity)?;
        let law_bytes = law_count
            .checked_mul(size_of::<Encoding<'_, ()>>())
            .ok_or_else(capacity)?;
        let bytes = site_bytes.checked_add(law_bytes).ok_or_else(capacity)?;
        let lease = storage.reserve(filament_exact::length_amount(bytes))?;
        let mut representations = with_capacity(site_count)?;
        let mut sites = with_capacity(site_count)?;
        let mut draw_words = 0usize;
        let mut encodings = with_capacity(law_count)?;
        let (unwind, unwind_storage) = checked_unwind(program, bounds, storage)?;
        let (definitions, _scratch) = site_definitions(program, bounds, storage)?;

        for (site, entry) in program.indexed_sites() {
            bounds.poll()?;
            let definition = definitions[site.ordinal() as usize];
            let Some(output) = definition.slot else {
                continue;
            };
            let read = entry.value().ok_or_else(invalid)?;
            let representation = program.representation(
                site,
                with_slot(output)?,
                RepresentationValidity::ExactDomain,
            )?;
            let symbolic = definition.original_read && entry_draw(read.read());
            let purpose = if !symbolic {
                SitePurpose::Observation
            } else if existing_clause_abi {
                SitePurpose::ExistingClauseDraw
            } else {
                SitePurpose::SymbolicDraw
            };
            let physical = FiniteLayout::new(
                program,
                site,
                read.shape(),
                purpose,
                population,
                bounds,
                storage,
            )?;
            sites.push(SiteLayout {
                physical,
                draw: None,
            });
            representations.push(representation);
        }
        for &id in program.read_site_ids() {
            bounds.poll()?;
            let read = program.site(id).ok_or_else(invalid)?.read();
            if entry_draw(read) {
                let index = representation_index(&representations, id).ok_or_else(invalid)?;
                let layout = &mut sites[index];
                let end = draw_words
                    .checked_add(layout.physical.slots().lanes().len())
                    .ok_or_else(capacity_stop)?;
                layout.draw = Some(draw_words..end);
                draw_words = end;
            }
        }
        encodings.resize_with(law_count, || Encoding::Exact);
        let invocation = match (member.operation(), member.invocation()) {
            (Some(operation), Invocation::Call(snapshot, resolved)) => Some((
                operation,
                InvocationLoan {
                    snapshot: *snapshot,
                    abi: resolved.abi(),
                },
            )),
            (None, Invocation::InputsOnly) => None,
            _ => return Err(invalid().into()),
        };
        let plan = Self {
            program,
            invocation,
            representations,
            sites,
            draw_words,
            encodings,
            unwind,
            _unwind_storage: unwind_storage,
            bounds,
            storage,
            population,
            _source: PhantomData,
            _lease: lease,
        };
        member.material(plan).map_err(Into::into)
    }

    /// The original site, validity and draw position in the one material order.
    pub fn manifest(&self) -> impl ExactSizeIterator<Item = (&Representation, &SiteLayout)> {
        self.representations.iter().zip(&self.sites)
    }

    /// The original ordered operands and results, including actions without a physical value.
    #[implements("FR-060-AC-1", "FR-060-AC-6")]
    pub fn site_instructions(&self) -> impl Iterator<Item = SiteInstruction<'_, 'a>> {
        self.program.site_instructions()
    }

    fn draws(&self) -> impl Iterator<Item = (&Representation, &SiteLayout, &Range<usize>)> {
        self.program.read_site_ids().iter().filter_map(|&site| {
            let index = representation_index(&self.representations, site)?;
            let layout = &self.sites[index];
            Some((&self.representations[index], layout, layout.draw.as_ref()?))
        })
    }

    pub const fn draw_count(&self) -> usize {
        self.draw_words
    }

    /// The physical lanes consumed by generation and playback, in draw order.
    pub fn draw_lanes(&self) -> impl Iterator<Item = (usize, &Lane)> {
        self.draws()
            .flat_map(|(_, site, range)| range.clone().zip(site.physical.slots().lanes()))
    }

    pub const fn execution_scope(&self) -> (&Bounds, &StorageBudget) {
        (self.bounds, self.storage)
    }

    /// Emit physical Kani draws and their validity into the current artifact writer.
    ///
    /// Each name's numeric suffix is its concrete playback position.
    #[implements("FR-025-AC-24", "FR-060-AC-6")]
    pub fn write_draws(&self, writer: &mut impl std::fmt::Write) -> Result<(), MaterialError<'a>> {
        self.bounds.poll()?;
        let mut string_support_written = false;
        for (representation, site, draw) in self.draws() {
            self.bounds.poll()?;
            let start = draw.start;
            let binding = |index| draw_binding(start + index);
            let activation = |index| format!("cg_active_{}", start + index);
            for (index, lane) in site.physical.slots().lanes().iter().enumerate() {
                self.bounds.poll()?;
                let refusal = || MaterialError::EmitSite(representation.site());
                let validity = site
                    .physical
                    .slots()
                    .rust_validity(index, binding, activation)
                    .ok_or_else(refusal)?;
                let ty = match lane.domain.primitive() {
                    Primitive::Boolean => "bool",
                    Primitive::I64 => "i64",
                };
                writeln!(
                    writer,
                    "let {}: {ty} = kani::any();\nlet {}: bool = {};\nkani::assume({});",
                    binding(index),
                    activation(index),
                    validity.active,
                    validity.value,
                )
                .map_err(|_| refusal())?;
            }
            for node in site.physical.nodes() {
                self.bounds.poll()?;
                let Some(native::NativeLayout::String(words)) = &node.native else {
                    continue;
                };
                let site = representation.site();
                if !string_support_written {
                    writer
                        .write_str(include_str!("proof_material/string_draw.rs"))
                        .map_err(|_| MaterialError::EmitSite(site))?;
                    string_support_written = true;
                }
                words.write_string_admission(writer, start, site, self.bounds)?;
            }
        }
        Ok(())
    }

    /// Validate the complete physical vector before asking FSL to admit any reconstructed site.
    pub fn validate_playback<'value>(
        &self,
        words: &'value [Word],
    ) -> Result<ValidatedPlayback<'value>, MaterialError<'a>> {
        self.bounds.poll()?;
        if words.len() != self.draw_words {
            return Err(LayoutError::Arity {
                expected: self.draw_words,
                provided: words.len(),
            }
            .into());
        }
        for (representation, site, range) in self.draws() {
            self.bounds.poll()?;
            site.physical
                .slots()
                .validate(&words[range.clone()], self.bounds)
                .map_err(|cause| MaterialError::SiteLayout {
                    site: representation.site(),
                    cause,
                })?;
        }
        Ok(ValidatedPlayback {
            program: self.program.id(),
            words,
        })
    }

    /// Reify an admitted draw into its original checked site domain.
    pub fn reify_draw(
        &self,
        program: &Program<'a>,
        site: SiteId,
        playback: ValidatedPlayback<'_>,
    ) -> Result<Value, MaterialError<'a>> {
        let (layout, words) = self.playback_site(program, site, playback)?;
        if layout.contains_population() {
            return Err(MaterialError::RequiresPopulationCandidate(site));
        }
        decode::decode(program, layout, site, words, self.bounds, self.storage)
    }

    /// Borrow the validated population draw for model-owned snapshot replay.
    pub fn population_draw<'value>(
        &self,
        program: &Program<'a>,
        site: SiteId,
        playback: ValidatedPlayback<'value>,
    ) -> Result<Option<PopulationSiteWords<'value>>, MaterialError<'a>> {
        let (layout, words) = self.playback_site(program, site, playback)?;
        if !layout.contains_population() {
            return Ok(None);
        }
        if layout.nodes()[0].population.is_none() {
            return Err(MaterialError::RequiresPopulationCandidate(site));
        }
        Ok(Some(PopulationSiteWords { site, words }))
    }

    fn playback_site<'value>(
        &self,
        program: &Program<'a>,
        site: SiteId,
        playback: ValidatedPlayback<'value>,
    ) -> Result<(&FiniteLayout, &'value [Word]), MaterialError<'a>> {
        if program.id() != self.program.id() || playback.program != self.program.id() {
            return Err(Diagnostic::at(DiagnosticCode::ForeignOwner, program.original()).into());
        }
        let index = representation_index(&self.representations, site)
            .ok_or_else(|| Diagnostic::at(DiagnosticCode::ForeignOwner, program.original()))?;
        let range = self.sites[index]
            .draw
            .as_ref()
            .ok_or_else(|| Diagnostic::at(DiagnosticCode::MissingMember, program.original()))?;
        let layout = &self.sites[index].physical;
        debug_assert_eq!(layout.nodes()[0].shape, self.representations[index].shape());
        Ok((layout, &playback.words[range.clone()]))
    }

    /// Convert an original checked observation to its physical lanes.
    pub fn observe(
        &self,
        program: &Program<'a>,
        site: SiteId,
        value: &Value,
        words: &mut [Word],
    ) -> Result<(), MaterialError<'a>> {
        self.observe_value(program, site, value, None, words)
    }

    /// Convert a candidate admitted by the original population owner at the same physical sites.
    pub fn observe_snapshot(
        &self,
        program: &Program<'a>,
        site: SiteId,
        value: &Value,
        candidate: &ProofPopulationSnapshot<'_>,
        words: &mut [Word],
    ) -> Result<(), MaterialError<'a>> {
        self.observe_value(program, site, value, Some(candidate), words)
    }

    fn observe_value(
        &self,
        program: &Program<'a>,
        site: SiteId,
        value: &Value,
        candidate: Option<&ProofPopulationSnapshot<'_>>,
        words: &mut [Word],
    ) -> Result<(), MaterialError<'a>> {
        if program.id() != self.program.id() {
            return Err(Diagnostic::at(DiagnosticCode::ForeignOwner, program.original()).into());
        }
        let index = representation_index(&self.representations, site)
            .ok_or_else(|| Diagnostic::at(DiagnosticCode::ForeignOwner, program.original()))?;
        let admitted = transport::admit(
            program,
            self.representations[index].shape(),
            value,
            self.bounds,
            self.storage,
        )
        .map_err(MaterialError::Transport)?;
        let layout = &self.sites[index].physical;
        observe::observe(
            program,
            &admitted,
            candidate,
            self.population,
            layout,
            site,
            words,
            self.bounds,
            self.storage,
        )
    }
}

/// The stable Rust binding name of one indexed playback position.
pub fn draw_binding(position: usize) -> String {
    format!("cg_draw_{position}")
}

/// All recorded words have passed the physical rules of their one original program.
#[derive(Clone, Copy)]
pub struct ValidatedPlayback<'a> {
    program: ProgramId,
    words: &'a [Word],
}

fn entry_draw(read: ReadSite<'_>) -> bool {
    read.phase() == Phase::Entry && read.binding().is_some()
}

fn representation_index(representations: &[Representation], site: SiteId) -> Option<usize> {
    representations
        .binary_search_by_key(&site.ordinal(), |entry| entry.site().ordinal())
        .ok()
        .filter(|&index| representations[index].site() == site)
}

/// Retain one original bound per iteration in sealed instruction order.
#[implements("FR-060-AC-1", "FR-060-AC-5")]
fn checked_unwind<'a>(
    program: &Program<'a>,
    bounds: &Bounds,
    storage: &StorageBudget,
) -> Result<(Vec<BoundId>, StorageLease), MaterialError<'a>> {
    let mut count = 0usize;
    for instruction in program.site_instructions() {
        bounds.poll()?;
        if let Op::Iterate(id, _) = instruction.operation() {
            if program
                .bound(id.ordinal())
                .is_none_or(|(original, _)| original != *id)
            {
                return Err(
                    Diagnostic::at(DiagnosticCode::ForeignOwner, program.original()).into(),
                );
            }
            count = count.checked_add(1).ok_or_else(capacity_stop)?;
        }
    }
    let (mut unwind, lease) = funded_capacity(count, storage)?;
    if count != 0 {
        for instruction in program.site_instructions() {
            bounds.poll()?;
            if let Op::Iterate(id, _) = instruction.operation() {
                unwind.push(*id);
            }
        }
    }
    Ok((unwind, lease))
}

#[derive(Clone, Copy, Default)]
struct SiteDefinition {
    slot: Option<Slot>,
    original_read: bool,
}

fn site_definitions<'a>(
    program: &Program<'a>,
    bounds: &Bounds,
    storage: &StorageBudget,
) -> Result<(Vec<SiteDefinition>, StorageLease), MaterialError<'a>> {
    let invalid = || Diagnostic::at(DiagnosticCode::InvalidProgram, program.original());
    let count = program.indexed_sites().len();
    let bytes = count
        .checked_mul(size_of::<SiteDefinition>())
        .ok_or(Stop::Physical(PhysicalStop::Capacity {
            requested: Needed::Unrepresentable,
        }))?;
    let lease = storage.reserve(filament_exact::length_amount(bytes))?;
    let mut selected = with_capacity(count)?;
    selected.resize(count, SiteDefinition::default());
    for instruction in program.site_instructions() {
        bounds.poll()?;
        for &(slot, shape) in instruction.outputs() {
            bounds.poll()?;
            if program.slot_shape(slot) != Some(shape) {
                return Err(invalid().into());
            }
            if let Some(id) = slot.site() {
                let site = program.site(id).ok_or_else(invalid)?;
                if site.shape() != shape
                    || selected[id.ordinal() as usize].slot.replace(slot).is_some()
                {
                    return Err(invalid().into());
                }
            }
        }
    }
    for &id in program.read_site_ids() {
        bounds.poll()?;
        program.site(id).ok_or_else(invalid)?;
        let definition = &mut selected[id.ordinal() as usize];
        if definition.slot.is_none() {
            return Err(Diagnostic::at(DiagnosticCode::MissingMember, program.original()).into());
        }
        definition.original_read = true;
    }
    Ok((selected, lease))
}

fn decode_scalar<'a>(
    shape: &Shape<'a>,
    lanes: &[Lane],
    words: &[Word],
    site: SiteId,
    bounds: &Bounds,
    storage: &StorageBudget,
) -> Result<Value, MaterialError<'a>> {
    let invalid = || MaterialError::NoncanonicalSite(site);
    match (shape, words) {
        (Shape::Bool, [Word::Boolean(value)]) => Ok(Value::Boolean(*value)),
        (Shape::Scalar(ScalarLaw::Integral(_)), _) => Ok(Value::Integer(Integer::from(
            decode_integer(words).ok_or_else(invalid)?,
        ))),
        (Shape::Scalar(ScalarLaw::Fraction(_)), _) => {
            decode_rational(lanes, words, site, bounds, storage).map(Value::Rational)
        }
        (Shape::Scalar(ScalarLaw::Quantity(QuantityDomain::Carrier(carried))), _) => {
            let magnitude = match carried.carrier() {
                QuantityCarrier::Integer { .. } => Rational::from_parts(
                    &Integer::from(decode_integer(words).ok_or_else(invalid)?),
                    &Integer::from(1i64),
                    bounds,
                    storage,
                )?,
                QuantityCarrier::Rational(_) => {
                    decode_rational(lanes, words, site, bounds, storage)?
                }
                QuantityCarrier::Decimal(domain) => Decimal::from_coefficient(
                    Integer::from(decode_integer(words).ok_or_else(invalid)?),
                    domain.max_scale(),
                    bounds,
                    storage,
                )?
                .representation()
                .to_rational(bounds, storage)?,
            };
            Ok(Value::Quantity(Quantity::new(
                magnitude,
                carried.unit().clone(),
            )))
        }
        (Shape::Tag(declaration), [Word::I64(rank)]) => {
            let rank = u32::try_from(*rank).map_err(|_| invalid())?;
            let variant = declaration
                .variants()
                .nth(rank as usize)
                .ok_or_else(invalid)?;
            Ok(Value::Enum(EnumMember::construct(
                variant.clone(),
                rank,
                bounds,
                storage,
            )?))
        }
        (Shape::Scalar(ScalarLaw::Ieee(float)), [Word::I64(bits)]) => {
            let bits = bits.cast_unsigned();
            Ok(Value::Float(match float.width() {
                IeeeWidth::Binary32 => {
                    IeeeValue::binary32(u32::try_from(bits).map_err(|_| invalid())?)
                }
                IeeeWidth::Binary64 => IeeeValue::binary64(bits),
            }))
        }
        (Shape::Scalar(ScalarLaw::Timestamp), _) => {
            let raw = decode_integer(words).ok_or_else(invalid)?;
            let mut text = FixedWriter::new();
            write!(text, "{raw}").map_err(|_| invalid())?;
            Ok(Value::Timestamp(Timestamp::from_canonical_text(
                text.as_str().ok_or_else(invalid)?,
                bounds,
                storage,
            )?))
        }
        (Shape::Scalar(ScalarLaw::Uuid), [Word::I64(first), Word::I64(last)]) => {
            let text = uuid_text(*first, *last);
            let text = std::str::from_utf8(&text).map_err(|_| invalid())?;
            Ok(Value::Uuid(
                Uuid::from_canonical_text(text).map_err(|_| invalid())?,
            ))
        }
        _ => Err(MaterialError::UnsupportedSite(site)),
    }
}

fn decode_rational<'a>(
    lanes: &[Lane],
    words: &[Word],
    site: SiteId,
    bounds: &Bounds,
    storage: &StorageBudget,
) -> Result<Rational, MaterialError<'a>> {
    let invalid = || MaterialError::NoncanonicalSite(site);
    let numerator_len = if matches!(
        lanes.first().map(|lane| lane.domain),
        Some(Domain::Signed { .. })
    ) {
        1
    } else {
        2
    };
    let (numerator, denominator) = words.split_at_checked(numerator_len).ok_or_else(invalid)?;
    let numerator = Integer::from(decode_integer(numerator).ok_or_else(invalid)?);
    let denominator = Integer::from(decode_integer(denominator).ok_or_else(invalid)?);
    let rational = Rational::from_parts(&numerator, &denominator, bounds, storage)?;
    if rational.numerator() != &numerator || rational.denominator() != &denominator {
        return Err(invalid());
    }
    Ok(rational)
}

fn encode_scalar(
    shape: &Shape<'_>,
    value: &Value,
    lanes: &[Lane],
    words: &mut [Word],
) -> Option<()> {
    match (value, words) {
        (Value::Boolean(value), [word]) => *word = Word::Boolean(*value),
        (Value::Integer(value), words) => encode_integer(signed_word(value)?, words)?,
        (Value::Rational(value), words) => encode_rational(value, lanes, words)?,
        (Value::Quantity(value), words) => {
            let Shape::Scalar(ScalarLaw::Quantity(QuantityDomain::Carrier(carried))) = shape else {
                return None;
            };
            match carried.carrier() {
                QuantityCarrier::Integer { .. } => {
                    encode_integer(signed_word(value.magnitude().numerator())?, words)?
                }
                QuantityCarrier::Rational(_) => encode_rational(value.magnitude(), lanes, words)?,
                QuantityCarrier::Decimal(_) => return None,
            }
        }
        (Value::Enum(value), [word]) => *word = Word::I64(i64::from(value.rank())),
        (Value::Float(value), [word]) => *word = Word::I64(value.bits().cast_signed()),
        (Value::Timestamp(value), words) => encode_integer(value.nanoseconds(), words)?,
        (Value::Uuid(value), [first, last]) => {
            let bytes = value.octets();
            *first = Word::I64(i64::from_be_bytes(bytes[..8].try_into().ok()?));
            *last = Word::I64(i64::from_be_bytes(bytes[8..].try_into().ok()?));
        }
        _ => return None,
    }
    Some(())
}

fn encode_checked_leaf(
    shape: &Shape<'_>,
    value: &Value,
    lanes: &[Lane],
    words: &mut [Word],
    bounds: &Bounds,
    storage: &StorageBudget,
) -> Result<Option<()>, Stop> {
    if let (
        Shape::Scalar(ScalarLaw::Quantity(QuantityDomain::Carrier(descriptor))),
        Value::Quantity(quantity),
    ) = (shape, value)
    {
        if let QuantityCarrier::Decimal(domain) = descriptor.carrier() {
            let placed = domain.place(quantity.magnitude(), bounds, storage)?;
            if placed.loss().is_some() {
                return Ok(None);
            }
            return Ok(signed_word(placed.value().representation().coefficient())
                .and_then(|coefficient| encode_integer(coefficient, words)));
        }
    }
    Ok(encode_scalar(shape, value, lanes, words))
}

fn encode_rational(value: &Rational, lanes: &[Lane], words: &mut [Word]) -> Option<()> {
    let numerator_len = if matches!(lanes.first()?.domain, Domain::Signed { .. }) {
        1
    } else {
        2
    };
    let (numerator, denominator) = words.split_at_mut_checked(numerator_len)?;
    encode_integer(signed_word(value.numerator())?, numerator)?;
    encode_integer(signed_word(value.denominator())?, denominator)
}

fn decode_integer(words: &[Word]) -> Option<i128> {
    match words {
        [Word::I64(value)] => Some(i128::from(*value)),
        [Word::I64(low), Word::I64(high)] => Some(
            Signed128 {
                low: *low,
                high: *high,
            }
            .join(),
        ),
        _ => None,
    }
}

fn encode_integer(value: i128, words: &mut [Word]) -> Option<()> {
    match words {
        [word] => *word = Word::I64(i64::try_from(value).ok()?),
        [low, high] => {
            let wide = Signed128::split(value);
            *low = Word::I64(wide.low);
            *high = Word::I64(wide.high);
        }
        _ => return None,
    }
    Some(())
}

fn uuid_text(first: i64, last: i64) -> [u8; 36] {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut text = [b'-'; 36];
    let mut digits = first
        .to_be_bytes()
        .into_iter()
        .chain(last.to_be_bytes())
        .flat_map(|byte| [byte >> 4, byte & 0x0f]);
    for (index, byte) in text.iter_mut().enumerate() {
        if !matches!(index, 8 | 13 | 18 | 23) {
            *byte = HEX[usize::from(digits.next().expect("two UUID words contain 32 digits"))];
        }
    }
    text
}

fn signed_word(value: &Integer) -> Option<i128> {
    if let Some(unsigned) = value.to_u64() {
        return Some(i128::from(unsigned));
    }
    let bits = value.magnitude_bits();
    if bits >= 128 {
        return (bits == 128 && value == &Integer::from(i128::MIN)).then_some(i128::MIN);
    }
    // Exact's unsigned extractor cannot borrow a negative or wide native carrier.
    // Its exact magnitude bit count limits comparisons to one signed magnitude interval.
    let minimum = 1_i128 << bits.checked_sub(1)?;
    let maximum = minimum | (minimum - 1);
    let (mut low, mut high) = if value.is_negative() {
        (-maximum, -minimum)
    } else {
        (minimum, maximum)
    };
    while low <= high {
        let candidate = low.midpoint(high);
        match value.cmp(&Integer::from(candidate)) {
            Ordering::Equal => return Some(candidate),
            Ordering::Less => high = candidate.checked_sub(1)?,
            Ordering::Greater => low = candidate.checked_add(1)?,
        }
    }
    None
}

struct FixedWriter {
    bytes: [u8; 40],
    written: usize,
}

impl FixedWriter {
    const fn new() -> Self {
        Self {
            bytes: [0; 40],
            written: 0,
        }
    }

    fn as_str(&self) -> Option<&str> {
        std::str::from_utf8(&self.bytes[..self.written]).ok()
    }
}

impl std::fmt::Write for FixedWriter {
    fn write_str(&mut self, text: &str) -> std::fmt::Result {
        let end = self.written + text.len();
        self.bytes
            .get_mut(self.written..end)
            .ok_or(std::fmt::Error)?
            .copy_from_slice(text.as_bytes());
        self.written = end;
        Ok(())
    }
}

fn with_capacity<T>(len: usize) -> Result<Vec<T>, Stop> {
    let mut values = Vec::new();
    values.try_reserve_exact(len).map_err(|_| {
        Stop::Physical(PhysicalStop::Allocation {
            requested_bytes: len.saturating_mul(size_of::<T>()),
        })
    })?;
    Ok(values)
}

fn funded_capacity<T>(len: usize, storage: &StorageBudget) -> Result<(Vec<T>, StorageLease), Stop> {
    let bytes = len.checked_mul(size_of::<T>()).ok_or_else(capacity_stop)?;
    let lease = storage.reserve(filament_exact::length_amount(bytes))?;
    Ok((with_capacity(len)?, lease))
}

fn capacity_stop() -> Stop {
    Stop::Physical(PhysicalStop::Capacity {
        requested: Needed::Unrepresentable,
    })
}

fn with_slot(slot: Slot) -> Result<Box<[Slot]>, Stop> {
    let mut slots = with_capacity(1)?;
    slots.push(slot);
    Ok(slots.into_boxed_slice())
}
