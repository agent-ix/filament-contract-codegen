// SPDX-License-Identifier: AGPL-3.0-or-later
//! Bind a checked FSL member's source sites to Codegen's indexed Rust ABI.

use std::{fmt::Write as _, marker::PhantomData, mem::size_of};

use filament_contract_model::{
    CheckedNodeId, CheckedTerm, ExactTypeProjection, ExactTypeProjectionBoundedError,
};
use filament_exact::{
    Bounds, Integer, NativeIntegerInterval, Needed, PhysicalStop, Stop, StorageBudget,
    StorageLease, Value,
};
use fsl_proof_ir::{
    inventory::ProofTool,
    rule::RuleKind,
    shape::{Declarations, Extent, ScalarLaw, Shape},
    term::{
        original_reads, prepare_member, BoundId, Bounds as ProofBounds, CheckedOperation,
        Diagnostic, DiagnosticCode, Encoding, Invocation, Material, MemberOrigin, MemberSource,
        Occurrence, Op, Phase, PhysicalPlan, PreparedMember, Program, ProgramId, ProofRefusal,
        ReadSite, Receipt, Representation, RepresentationValidity, SiteId, Slot,
    },
    transport::{self, TransportError},
};
use ix_trace_rs::implements;

use super::physical_layout::{Activity, Domain, Lane, LayoutError, PhysicalSlots, Word};

/// A preparation, layout or replay refusal at the original checked site.
#[derive(Debug)]
pub enum MaterialError<'a> {
    Proof(ProofRefusal<'a>),
    Layout(LayoutError),
    Transport(TransportError),
    UnsupportedSite(SiteId),
    RequiresBound(SiteId),
    UnboundOccurrence {
        original: Occurrence<'a>,
        input: CheckedNodeId,
    },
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
    occurrence: Occurrence<'a>,
    phase: Phase,
    path: &'a CheckedTerm,
    projection: ExactTypeProjection,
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
        for _ in census.inputs() {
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
        for input in census.inputs() {
            bounds.poll()?;
            let occurrence = input_occurrence(selection.original, input, bounds)?;
            types.push(ProjectedRead {
                occurrence,
                phase: Phase::Entry,
                path: &occurrence.original().body,
                projection: project(occurrence, input)?,
            });
        }
        let condition = census.condition();
        types.push(ProjectedRead {
            occurrence: condition.original(),
            phase: condition.phase(),
            path: condition.path(),
            projection: project(condition.original(), condition.type_subject())?,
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
            reads.push(ReadSite::project(
                read.occurrence,
                read.phase,
                0,
                read.path,
                read.projection.value_type(),
            ));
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

fn input_occurrence<'a>(
    source: Occurrence<'a>,
    input: &CheckedNodeId,
    bounds: &Bounds,
) -> Result<Occurrence<'a>, MaterialError<'a>> {
    let package = source.package();
    let unbound = || MaterialError::UnboundOccurrence {
        original: source,
        input: input.clone(),
    };
    for (node, structural) in package
        .resolved_graph()
        .nodes
        .iter()
        .zip(package.structural_keys())
    {
        bounds.poll()?;
        if &node.node_id == input || structural.as_ref() == input {
            let [occurrence] = node.occurrences.as_slice() else {
                return Err(unbound());
            };
            return Occurrence::from_checked(package, input, occurrence).ok_or_else(unbound);
        }
    }
    Err(unbound())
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
    program: ProgramId,
    invocation: Option<(CheckedOperation<'a>, InvocationLoan<'a, Snapshot, Abi>)>,
    representations: Vec<Representation>,
    sites: Vec<SiteLayout>,
    manifest: PhysicalSlots,
    encodings: Vec<Encoding<'a, ()>>,
    lemmas: &'program [Receipt],
    bounds: &'a Bounds,
    storage: &'a StorageBudget,
    _source: PhantomData<fn() -> Job>,
    _lease: StorageLease,
}

/// The physical validity rule for a site and its draw position, if it is a symbolic input.
#[derive(Clone, Copy, Debug)]
pub struct SiteLayout {
    pub domain: Domain,
    pub draw: Option<usize>,
}

impl<'a, Job, Snapshot, Abi> PhysicalPlan for KaniMaterial<'_, 'a, Job, Snapshot, Abi> {
    type Source = Job;
    type Agreement = ();
    type Invocation = InvocationLoan<'a, Snapshot, Abi>;

    fn program(&self) -> ProgramId {
        self.program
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
        &[]
    }

    fn lemmas(&self) -> &[Receipt] {
        self.lemmas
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
        let is_draw =
            |id, phase| phase == Phase::Entry && !program.goals().any(|goal| goal.site() == id);
        let draw_count = program
            .indexed_sites()
            .filter(|(id, site)| is_draw(*id, site.read().phase()))
            .count();
        let mut manifest = PhysicalSlots::new(draw_count, bounds, storage)?;
        let mut encodings = with_capacity(law_count)?;
        let slots = read_slots(program, bounds, storage)?;

        for (site, read) in program.indexed_sites() {
            bounds.poll()?;
            let output = slots.0[site.ordinal() as usize]
                .ok_or_else(|| Diagnostic::at(DiagnosticCode::MissingMember, program.original()))?;
            let representation = program.representation(
                site,
                with_slot(output)?,
                RepresentationValidity::ExactDomain,
            )?;
            let domain = match program.shape(read.shape()).ok_or_else(invalid)? {
                Shape::Bool => Domain::Boolean,
                Shape::Scalar(ScalarLaw::Integral(Extent::Finite(interval))) => {
                    let native = NativeIntegerInterval::try_from(*interval)
                        .map_err(|_| MaterialError::UnsupportedSite(site))?;
                    let minimum = i64::try_from(native.lower())
                        .map_err(|_| MaterialError::UnsupportedSite(site))?;
                    let maximum = i64::try_from(native.upper())
                        .map_err(|_| MaterialError::UnsupportedSite(site))?;
                    Domain::Signed { minimum, maximum }
                }
                Shape::Scalar(ScalarLaw::Integral(Extent::Mathematical)) => {
                    return Err(MaterialError::RequiresBound(site));
                }
                _ => return Err(MaterialError::UnsupportedSite(site)),
            };
            let draw = if is_draw(site, read.read().phase()) {
                Some(manifest.push(
                    Lane {
                        domain,
                        activity: Activity::Always,
                    },
                    bounds,
                )?)
            } else {
                None
            };
            sites.push(SiteLayout { domain, draw });
            representations.push(representation);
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
            program: program.id(),
            invocation,
            representations,
            sites,
            manifest,
            encodings,
            lemmas: program.dependencies(),
            bounds,
            storage,
            _source: PhantomData,
            _lease: lease,
        };
        member.material(plan).map_err(Into::into)
    }

    /// The original site, validity and draw position in the one material order.
    pub fn manifest(&self) -> impl ExactSizeIterator<Item = (&Representation, &SiteLayout)> {
        self.representations.iter().zip(&self.sites)
    }

    /// Validate the complete physical vector before asking FSL to admit any reconstructed site.
    pub fn validate_playback<'value>(
        &self,
        words: &'value [Word],
    ) -> Result<ValidatedPlayback<'value>, MaterialError<'a>> {
        self.manifest.validate(words, self.bounds)?;
        Ok(ValidatedPlayback {
            program: self.program,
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
        if program.id() != self.program || playback.program != self.program {
            return Err(Diagnostic::at(DiagnosticCode::ForeignOwner, program.original()).into());
        }
        let original = self
            .representations
            .get(site.ordinal() as usize)
            .filter(|original| original.site() == site)
            .ok_or_else(|| Diagnostic::at(DiagnosticCode::ForeignOwner, program.original()))?;
        let position = self.sites[site.ordinal() as usize]
            .draw
            .ok_or_else(|| Diagnostic::at(DiagnosticCode::MissingMember, program.original()))?;
        let word = playback.words[position];
        let value = match word {
            Word::Boolean(value) => Value::Boolean(value),
            Word::I64(value) => Value::Integer(Integer::from(value)),
        };
        transport::decode(program, original.shape(), value, self.bounds, self.storage)
            .map_err(MaterialError::Transport)
    }

    /// Convert an original checked site value to the lane already selected for it.
    pub fn observe(
        &self,
        program: &Program<'a>,
        site: SiteId,
        value: &Value,
    ) -> Result<Word, MaterialError<'a>> {
        if program.id() != self.program {
            return Err(Diagnostic::at(DiagnosticCode::ForeignOwner, program.original()).into());
        }
        let original = self
            .representations
            .get(site.ordinal() as usize)
            .filter(|original| original.site() == site)
            .ok_or_else(|| Diagnostic::at(DiagnosticCode::ForeignOwner, program.original()))?;
        let admitted =
            transport::admit(program, original.shape(), value, self.bounds, self.storage)
                .map_err(MaterialError::Transport)?;
        match admitted.exact() {
            Value::Boolean(value) => Ok(Word::Boolean(*value)),
            Value::Integer(value) => signed_word(value)
                .map(Word::I64)
                .ok_or(MaterialError::UnsupportedSite(site)),
            _ => Err(MaterialError::UnsupportedSite(site)),
        }
    }
}

/// All recorded words have passed the physical rules of their one original program.
#[derive(Clone, Copy)]
pub struct ValidatedPlayback<'a> {
    program: ProgramId,
    words: &'a [Word],
}

fn read_slots<'a>(
    program: &Program<'a>,
    bounds: &Bounds,
    storage: &StorageBudget,
) -> Result<(Vec<Option<Slot>>, StorageLease), MaterialError<'a>> {
    let invalid = || Diagnostic::at(DiagnosticCode::InvalidProgram, program.original());
    let count = program.indexed_sites().len();
    let bytes = count
        .checked_mul(size_of::<Option<Slot>>())
        .ok_or(Stop::Physical(PhysicalStop::Capacity {
            requested: Needed::Unrepresentable,
        }))?;
    let lease = storage.reserve(filament_exact::length_amount(bytes))?;
    let mut selected = with_capacity(count)?;
    selected.resize(count, None);
    for instruction in program.blocks().iter().flat_map(|block| block.body()) {
        bounds.poll()?;
        if matches!(instruction.operation(), Op::Read) {
            let id = instruction.site();
            let site = program.site(id).ok_or_else(invalid)?;
            let [(slot, output_shape)] = instruction.outputs() else {
                return Err(invalid().into());
            };
            if *output_shape != site.shape()
                || selected[id.ordinal() as usize].replace(*slot).is_some()
            {
                return Err(invalid().into());
            }
        }
    }
    Ok((selected, lease))
}

fn signed_word(value: &Integer) -> Option<i64> {
    if value.magnitude_bits() > 64 {
        return None;
    }
    let mut writer = FixedWriter {
        bytes: [0; 21],
        written: 0,
    };
    write!(writer, "{value}").ok()?;
    std::str::from_utf8(&writer.bytes[..writer.written])
        .ok()?
        .parse()
        .ok()
}

struct FixedWriter {
    bytes: [u8; 21],
    written: usize,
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
