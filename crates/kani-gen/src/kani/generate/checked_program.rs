//! Print a sealed proof member with the current Kani harness renderer.

use std::{marker::PhantomData, num::NonZeroU64, ops::Range, sync::Arc};

use filament_codegen_core::core::{
    artifact::Artifact,
    canonical::{funded_projection_len, FundedProjectionError},
    identity::HarnessPath,
    physical_layout::{Activity, Domain, Primitive, Signed128},
    proof_material::{
        draw_binding, signed_word, IntegerOffset, KaniMaterial, MaterialError, SiteLayout,
    },
    requirement::RequirementOccurrence,
};
use filament_contract_model::{
    CheckedNodeId, CheckedNodePathSegment, CheckedParameterDeclaration, ContractSourceV1,
};
use filament_exact::{
    length_amount, Bounds, NativeIntegerInterval, Needed, PhysicalStop, Stop, StorageBudget,
    StorageLease, Value, ValueType,
};
use fsl_package::{
    proof::{ProofJob, ProofSelectionRefusal, ProofSource, ProofTarget},
    BarePackage, ObligationIdentity,
};
use fsl_proof_ir::visit::Edge;
use fsl_proof_ir::{
    goal::{EvidenceIdentity, GoalKind},
    law::{Law, OperationId},
    rule::RuleKind,
    shape::{Presence, ScalarLaw, Shape, Tag},
    term::{
        Block, Child, CoverRole, Diagnostic, DiagnosticCode, Emit, Encoding, Instruction, Material,
        MemberSource, Op, PhysicalPlan, Program, ProofRefusal, ReadSite, Representation, Slot,
    },
};
use ix_trace_rs::implements;

use super::{
    clause::value::SCOPE,
    record::{scoped_record, ScopedRecordError},
    render,
    spec::{Cover, ExprText, HarnessSpec, Init, LetBinding, LetType, ProofKind, Statement},
};
use crate::kani::{
    abi::{adapter_options, witness_options, KaniPrimitiveType, KaniSolver, KaniUnwind},
    census::{dependency_readiness, ProofExecutionState},
    identity::{
        KaniV2ClauseObligationHarness, ObligationKind, ProofCeilings, ScalarIntegerRepresentation,
        ScalarObligationArgument, SymbolicArgumentBounds, SymbolicBounds,
        V2ClauseObligationIdentity, ValueClauseScope,
    },
};

mod sum;

/// The syntax artifact and the checked goal from which it was rendered.
pub struct EmittedProgram {
    goal: EvidenceIdentity,
    rust: Artifact,
    checks: ProgramChecks,
    source: StorageLease,
}

/// In-process evidence retained with the exact emitted source through staging.
#[derive(Clone, Debug)]
pub(crate) struct ProgramEvidence {
    pub(crate) goal: EvidenceIdentity,
    pub(crate) checks: ProgramChecks,
    _source: Arc<StorageLease>,
}

impl PartialEq for ProgramEvidence {
    fn eq(&self, other: &Self) -> bool {
        self.goal == other.goal && self.checks == other.checks
    }
}

impl Eq for ProgramEvidence {}

/// The assertion and cover selected in the emitted member.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ProgramChecks {
    assertion_line: u32,
    cover_line: u32,
    cover_role: CoverRole,
}

impl ProgramChecks {
    /// One-based position of the exact assertion, relative to the artifact.
    pub const fn assertion_line(self) -> u32 {
        self.assertion_line
    }

    /// One-based position of the exact cover, relative to the artifact.
    pub const fn cover_line(self) -> u32 {
        self.cover_line
    }

    /// The original checked role of the cover at that position.
    pub const fn cover_role(self) -> CoverRole {
        self.cover_role
    }

    /// The text of this assertion in Kani's concrete playback.
    pub const fn assertion_message(self) -> &'static str {
        ASSERTION
    }

    /// The final Kani-only draw, which must select the assertion in playback.
    pub const fn assertion_selector(self) -> &'static str {
        ASSERTION_SELECTOR
    }
}

impl EmittedProgram {
    /// The selected proof member's original goal identity.
    pub const fn goal(&self) -> EvidenceIdentity {
        self.goal
    }

    /// Borrow the Rust artifact while its original storage charge is live.
    pub const fn rust(&self) -> &Artifact {
        &self.rust
    }

    /// The exact artifact-relative checks the existing launcher must bind.
    pub const fn checks(&self) -> ProgramChecks {
        self.checks
    }

    pub(crate) fn into_parts(self) -> (Artifact, ProgramEvidence) {
        (
            self.rust,
            ProgramEvidence {
                goal: self.goal,
                checks: self.checks,
                _source: Arc::new(self.source),
            },
        )
    }
}

/// The shared Kani emitter over the planner's exact admitted material.
pub struct KaniProgramEmitter<'plan, 'source, Job, Snapshot, Abi> {
    goal: EvidenceIdentity,
    path: HarnessPath,
    unwind: KaniUnwind,
    solver: KaniSolver,
    plan: PhantomData<KaniMaterial<'plan, 'source, Job, Snapshot, Abi>>,
}

#[derive(Clone, Copy)]
enum RegionEnd {
    Otherwise,
    Close,
}

enum Work<'program, 'source> {
    Body(std::slice::Iter<'program, Instruction<'source>>),
    Enter(&'program Child, RegionEnd, Option<RegionLoan<'program>>),
    Return(&'program Block<'source>, RegionEnd, usize),
    Case(Case<'program>),
    CloseCase(Slot, usize),
}

#[derive(Clone, Copy)]
enum RegionLoan<'program> {
    Payload(sum::Packed<'program>, Tag),
    Present(sum::Packed<'program>),
}

#[derive(Clone, Copy)]
struct Case<'program> {
    selector: sum::Packed<'program>,
    output: Slot,
    tags: &'program [Tag],
    children: &'program [Child],
    index: usize,
}

fn capacity() -> Stop {
    Stop::Physical(PhysicalStop::Capacity {
        requested: Needed::Unrepresentable,
    })
}

fn allocation(requested_bytes: usize) -> Stop {
    Stop::Physical(PhysicalStop::Allocation { requested_bytes })
}

fn retain_scope_copies(source: &mut StorageLease, bytes: usize) -> Result<(), Stop> {
    // The harness retains the identity and record again in its generation seal.
    let copies = bytes.checked_mul(2).ok_or_else(capacity)?;
    source.resize(
        source
            .bytes()
            .checked_add(length_amount(copies))
            .ok_or_else(capacity)?,
    )
}

fn value_clause_parameter(read: ReadSite<'_>) -> Option<(&CheckedNodeId, SymbolicBounds)> {
    let target = read.binding()?.target();
    let domain = match read.domain() {
        ValueType::Boolean => SymbolicBounds::Boolean,
        ValueType::Int(domain) => {
            let interval = NativeIntegerInterval::try_from(domain).ok()?;
            SymbolicBounds::Integer {
                minimum: i64::try_from(interval.lower()).ok()?,
                maximum: i64::try_from(interval.upper()).ok()?,
            }
        }
        _ => return None,
    };
    Some((target, domain))
}

fn value_clause_scope<'a>(
    program: &Program<'a>,
    job: &ProofJob<'a>,
    (bounds, storage): (&Bounds, &StorageBudget),
    source: &mut StorageLease,
) -> Result<Option<ValueClauseScope>, ProofRefusal<'a>> {
    let ProofSource::Function(declaration) = job.source() else {
        return Ok(None);
    };
    if program.kind() != RuleKind::Value {
        return Ok(None);
    }
    for site in program.reads() {
        bounds.poll()?;
        if value_clause_parameter(site.read()).is_none() {
            return Ok(None);
        }
    }

    let selected = job.original();
    let count = program.reads().len();
    let parameter_bytes = count
        .checked_mul(std::mem::size_of::<SymbolicArgumentBounds>())
        .ok_or_else(capacity)?;
    let scope_bytes = declaration
        .node_id
        .path
        .len()
        .checked_add(selected.node().path.len())
        .and_then(|length| length.checked_mul(std::mem::size_of::<CheckedNodePathSegment>()))
        .and_then(|bytes| bytes.checked_add(parameter_bytes))
        .ok_or_else(capacity)?;
    retain_scope_copies(source, scope_bytes)?;
    let mut parameters = Vec::new();
    parameters
        .try_reserve_exact(count)
        .map_err(|_| allocation(parameter_bytes))?;
    for site in program.reads() {
        bounds.poll()?;
        let read = site.read();
        let missing = || Diagnostic::at(DiagnosticCode::MissingMember, read.occurrence());
        let (target, domain) = value_clause_parameter(read).ok_or_else(missing)?;
        let path_bytes = target
            .path
            .len()
            .checked_mul(std::mem::size_of::<CheckedNodePathSegment>())
            .ok_or_else(capacity)?;
        let mut declaration_storage = storage.reserve(length_amount(path_bytes))?;
        // The original parameter term includes the two strings copied by the reader.
        funded_projection_len(
            read.path(),
            bounds,
            &mut declaration_storage,
            NonZeroU64::MIN,
        )
        .map_err(|error| match error {
            FundedProjectionError::Projection(_) => ProofRefusal::from(missing()),
            FundedProjectionError::Stopped(stop) => ProofRefusal::Stopped(stop),
        })?;
        let CheckedParameterDeclaration { name, node, level } = selected
            .package()
            .parameter_declaration(target)
            .map_err(|_| missing())?;
        drop((node, level));
        let name_bytes = length_amount(name.len())
            .checked_mul(2)
            .ok_or_else(capacity)?;
        declaration_storage.resize(name_bytes)?;
        source
            .merge(declaration_storage)
            .map_err(|_| Diagnostic::at(DiagnosticCode::ForeignOwner, read.occurrence()))?;
        parameters.push(SymbolicArgumentBounds {
            identifier: name.into(),
            bounds: domain,
        });
    }
    Ok(Some(ValueClauseScope {
        declaration: declaration.node_id.clone(),
        occurrence: RequirementOccurrence {
            node_id: selected.node().clone(),
            role: selected.site().role.clone(),
            ordinal: selected.site().ordinal,
        },
        parameters,
        decimal_parameters: Vec::new(),
        union_members: Default::default(),
        meaning: SCOPE,
    }))
}

struct Statements<'a> {
    body: Vec<Statement>,
    storage: &'a filament_exact::StorageBudget,
    items: StorageLease,
    text: StorageLease,
}

impl<'a> Statements<'a> {
    fn new(storage: &'a filament_exact::StorageBudget) -> Result<Self, Stop> {
        Ok(Self {
            body: Vec::new(),
            storage,
            items: storage.reserve(0)?,
            text: storage.reserve(length_amount(
                std::mem::size_of::<Cover>()
                    + ASSERTION.len()
                    + FEASIBILITY.len()
                    + PREMISE.len()
                    + LABEL.len(),
            ))?,
        })
    }

    fn reserve_item(&mut self) -> Result<(), Stop> {
        self.reserve_item_with_names(3)
    }

    fn reserve_item_with_names(&mut self, names: usize) -> Result<(), Stop> {
        let name_bytes = "cg_proof__case_".len()
            + u32::MAX.ilog10() as usize
            + 1
            + usize::MAX.ilog10() as usize
            + 1;
        // Account for a destination, one operand and the validator's copied name.
        let text = length_amount(names * name_bytes + "Some().is_some() == 4294967295_i64".len());
        self.text
            .resize(self.text.bytes().checked_add(text).ok_or_else(capacity)?)?;
        if self.body.len() == self.body.capacity() {
            let count = self
                .body
                .capacity()
                .checked_mul(2)
                .ok_or_else(capacity)?
                .max(4);
            let bytes = count
                .checked_mul(std::mem::size_of::<Statement>())
                .ok_or_else(capacity)?;
            let next = self.storage.reserve(length_amount(bytes))?;
            self.body
                .try_reserve_exact(count - self.body.len())
                .map_err(|_| allocation(bytes))?;
            self.items = next;
        }
        Ok(())
    }
}

impl<'plan, 'source, Job, Snapshot, Abi> KaniProgramEmitter<'plan, 'source, Job, Snapshot, Abi> {
    /// Select the original goal and the existing request's harness options.
    pub fn new(
        goal: EvidenceIdentity,
        path: HarnessPath,
        unwind: KaniUnwind,
        solver: KaniSolver,
    ) -> Self {
        Self {
            goal,
            path,
            unwind,
            solver,
            plan: PhantomData,
        }
    }
}

impl<'plan, 'source, Job, Snapshot, Abi> KaniProgramEmitter<'plan, 'source, Job, Snapshot, Abi>
where
    Job: MemberSource<'source, Snapshot, Abi>,
{
    /// Seal the emitted source for the existing ordered V2 clause runner.
    #[implements("FR-015-AC-193")]
    pub fn emit_harness<'a>(
        &mut self,
        material: &Material<'_, 'a, KaniMaterial<'plan, 'source, Job, Snapshot, Abi>>,
        job: &ProofJob<'a>,
        obligation: ObligationIdentity,
        ceilings: ProofCeilings,
    ) -> Result<KaniV2ClauseObligationHarness, ProofRefusal<'a>> {
        let program = material.program();
        let plan = material.plan();
        let original = program.original();
        let package = original.package();
        let (bounds, storage) = plan.execution_scope();
        let at = |code| Diagnostic::at(code, original);
        bounds.poll()?;
        let selected = job.original();
        let same_member = match job.source() {
            ProofSource::Requirement(requirement) => {
                program
                    .requirement()
                    .is_some_and(|row| std::ptr::eq(row, requirement))
                    && std::ptr::eq(original.original(), selected.original())
                    && std::ptr::eq(original.site(), selected.site())
            }
            ProofSource::Function(declaration)
                if std::ptr::eq(declaration, original.original()) =>
            {
                let target = job
                    .target(bounds, storage)
                    .map_err(|refusal| match refusal {
                        ProofSelectionRefusal::Stopped(stop) => ProofRefusal::Stopped(stop),
                        _ => at(DiagnosticCode::ForeignOwner).into(),
                    })?;
                matches!(target, ProofTarget::Rule { kind, .. } if kind == program.kind())
            }
            ProofSource::Function(_) => false,
        };
        if program.id() != self.goal.program()
            || !std::ptr::eq(selected.package(), package)
            || !same_member
            || u64::from(obligation.ordinal()) != selected.site().ordinal
            || obligation.model().is_some()
            || obligation.occurrence_role().is_some()
            || BarePackage::new(package)
                .node_key(selected.node(), bounds, storage)?
                .as_ref()
                != Some(obligation.node())
        {
            return Err(at(DiagnosticCode::ForeignOwner).into());
        }
        let kind = match program.kind() {
            RuleKind::Definedness | RuleKind::Function => ObligationKind::Definedness,
            RuleKind::Precondition => ObligationKind::Precondition,
            RuleKind::Value => ObligationKind::ValueClause,
            _ => return Err(at(DiagnosticCode::MissingMember).into()),
        };
        if plan.invocation().is_some() || !program.dependencies().is_empty() {
            return Err(at(DiagnosticCode::MissingMember).into());
        }
        let mut emitted = self.emit(material)?;
        let count = plan.draw_count();
        let name_bytes = draw_binding(count).len();
        let draw_bytes = count
            .checked_mul(
                std::mem::size_of::<ScalarObligationArgument>()
                    + std::mem::size_of::<String>()
                    + 2 * name_bytes,
            )
            .ok_or_else(capacity)?;
        let source_copy = emitted.rust.contents.len() + emitted.rust.path.len();
        let retained = length_amount(draw_bytes.checked_add(source_copy).ok_or_else(capacity)?);
        emitted.source.resize(
            emitted
                .source
                .bytes()
                .checked_add(retained)
                .ok_or_else(capacity)?,
        )?;
        let mut arguments = Vec::new();
        arguments
            .try_reserve_exact(count)
            .map_err(|_| allocation(draw_bytes))?;
        let mut boolean_draws = Vec::new();
        boolean_draws
            .try_reserve_exact(count)
            .map_err(|_| allocation(draw_bytes))?;
        let mut physical_draw: Option<PlaybackDraw> = None;
        for (position, lane) in plan.draw_lanes() {
            bounds.poll()?;
            let identifier = draw_binding(position);
            let (minimum, maximum) = match lane.domain {
                Domain::Boolean => {
                    boolean_draws.push(identifier.clone());
                    (0, 1)
                }
                Domain::Signed { minimum, maximum } => (minimum, maximum),
                domain => {
                    // Keep the admitted geometry for the remaining words of this draw.
                    if !physical_draw.is_some_and(|draw| (draw.start..draw.end).contains(&position))
                    {
                        physical_draw = playback_draw(program, position, plan.manifest(), bounds)?;
                    }
                    if let Some(draw) = physical_draw {
                        draw.playback_bounds(position)
                    } else if let Domain::Unsigned {
                        minimum: 0,
                        maximum,
                    } = domain
                    {
                        if !sum::is_rank(program, position, plan.manifest(), bounds)? {
                            return Err(at(DiagnosticCode::MissingMember).into());
                        }
                        (
                            0,
                            i64::try_from(maximum)
                                .map_err(|_| at(DiagnosticCode::MissingMember))?,
                        )
                    } else {
                        return Err(at(DiagnosticCode::MissingMember).into());
                    }
                }
            };
            arguments.push(ScalarObligationArgument {
                identifier,
                minimum,
                maximum,
            });
        }
        let path = self.path.to_string();
        let value_clause =
            value_clause_scope(program, job, (bounds, storage), &mut emitted.source)?;
        let identity = V2ClauseObligationIdentity {
            dependencies: Vec::new(),
            readiness: dependency_readiness(&[]),
            proof_execution_state: ProofExecutionState::NotRun,
            integer_representation: ScalarIntegerRepresentation::General,
            native_integer_selection: None,
            ceilings,
            package: ContractSourceV1 {
                name: package.name().into(),
                lock: package.lock().clone(),
            },
            clause: selected.node().clone(),
            collection_precondition: None,
            collection_operation: None,
            preservation_operation: None,
            preservation_constraint: None,
            value_clause,
            kind,
            requires: Vec::new(),
            oracle_symbol: String::new(),
            subject_path: String::new(),
            arguments,
            argument_groups: Vec::new(),
            boolean_draws,
            state_fields: Vec::new(),
            module_symbol: self.path.module.clone(),
            harness_symbol: self.path.harness.clone(),
            solver: self.solver,
            unwind: self.unwind,
            options: adapter_options(&path, self.unwind, self.solver, false),
            witness_options: witness_options(&path, self.unwind, self.solver, false),
        };
        let record = scoped_record(
            identity.module_symbol.as_str(),
            &identity,
            &emitted.rust,
            (bounds, storage),
            &mut emitted.source,
        )
        .map_err(|error| match error {
            ScopedRecordError::RenderFailed => {
                ProofRefusal::from(at(DiagnosticCode::InvalidProgram))
            }
            ScopedRecordError::Stopped(stop) => ProofRefusal::Stopped(stop),
        })?;
        Ok(KaniV2ClauseObligationHarness::generated_from_program(
            identity, obligation, emitted, record,
        ))
    }
}

impl<'plan, 'source, Job, Snapshot, Abi> Emit
    for KaniProgramEmitter<'plan, 'source, Job, Snapshot, Abi>
where
    Job: MemberSource<'source, Snapshot, Abi>,
{
    type Out = EmittedProgram;
    type Plan = KaniMaterial<'plan, 'source, Job, Snapshot, Abi>;

    #[implements("FR-015-AC-196", "FR-015-AC-192", "FR-015-AC-193")]
    fn emit<'a>(
        &mut self,
        material: &Material<'_, 'a, Self::Plan>,
    ) -> Result<EmittedProgram, ProofRefusal<'a>> {
        let program = material.program();
        let plan = material.plan();
        let (bounds, storage) = plan.execution_scope();
        bounds.poll()?;
        let refusal = |code| Diagnostic::at(code, program.original());
        if program.id() != plan.program() || program.id() != self.goal.program() {
            return Err(refusal(DiagnosticCode::ForeignOwner).into());
        }
        let goal = program
            .goal(self.goal.goal())
            .ok_or_else(|| refusal(DiagnosticCode::ForeignOwner))?;
        let missing = || refusal(DiagnosticCode::MissingMember);
        let block = &program.blocks()[program.entry().ordinal() as usize];
        if !block.params().is_empty()
            || !matches!(block.exit().operation(), Op::Return)
            || !block.exit().inputs().is_empty()
        {
            return Err(refusal(DiagnosticCode::InvalidProgram).into());
        }
        let mut statements = Statements::new(storage)?;
        let mut packed = sum::Bindings::new(storage)?;
        statements.reserve_item()?;
        statements.body.push(Statement::MaterialDraws);
        // Kani coalesces cover and assertion playback with identical draws.
        // Each original valuation still reaches both checks in separate executions.
        statements.reserve_item()?;
        statements.body.push(Statement::Input {
            name: ASSERTION_SELECTOR.to_owned(),
            ty: KaniPrimitiveType::Boolean,
            domain: (0, 1),
            then: Vec::new(),
        });
        // Each enclosing region can retain a continuation, an alternate arm
        // and a return. A cyclic block graph cannot be printed as Rust scopes.
        let stack_limit = program
            .blocks()
            .len()
            .checked_mul(3)
            .and_then(|count| count.checked_add(1))
            .ok_or_else(capacity)?;
        let stack_bytes = stack_limit
            .checked_mul(std::mem::size_of::<Work<'_, '_>>())
            .ok_or_else(capacity)?;
        let _stack = storage.reserve(length_amount(stack_bytes))?;
        let mut work = Vec::new();
        work.try_reserve_exact(stack_limit)
            .map_err(|_| allocation(stack_bytes))?;
        work.push(Work::Body(block.body().iter()));
        let mut assertion = false;
        let mut cover = None;
        let bool_name = |slot| boolean_name(program, slot).ok_or_else(missing);
        let int_name = |slot: Slot| {
            is_integer(program, slot)
                .then(|| format!("cg_proof_{}", slot.ordinal()))
                .ok_or_else(missing)
        };
        let expression =
            |text| ExprText::new(text).map_err(|_| refusal(DiagnosticCode::InvalidProgram));
        let bool_binding = |slot, value| {
            Ok::<_, Diagnostic<'a>>(Statement::Let(LetBinding {
                name: bool_name(slot)?,
                ty: Some(LetType::Boolean),
                mutable: false,
                init: Init::Expression(expression(value)?),
            }))
        };
        let int_binding = |slot, value| {
            Ok::<_, Diagnostic<'a>>(Statement::Let(LetBinding {
                name: int_name(slot)?,
                ty: Some(LetType::I128),
                mutable: false,
                init: Init::Expression(expression(value)?),
            }))
        };
        while let Some(current) = work.pop() {
            bounds.poll()?;
            let instruction = match current {
                Work::Body(mut instructions) => {
                    let Some(instruction) = instructions.next() else {
                        continue;
                    };
                    work.push(Work::Body(instructions));
                    instruction
                }
                Work::Enter((id, arguments), end, loan) => {
                    let child = &program.blocks()[id.ordinal() as usize];
                    let aliases = packed.mark();
                    let formals = child
                        .params()
                        .get(arguments.len()..)
                        .ok_or_else(|| refusal(DiagnosticCode::InvalidProgram))?;
                    if !matches!(child.exit().operation(), Op::Return)
                        || work.len().saturating_add(2) > stack_limit
                    {
                        return Err(refusal(DiagnosticCode::InvalidProgram).into());
                    }
                    for ((parameter, _), argument) in child.params().iter().zip(arguments.iter()) {
                        bounds.poll()?;
                        if let Some(original) = packed.get(*argument, bounds)? {
                            if !original.has_shape(program, *parameter) {
                                return Err(missing().into());
                            }
                            packed.bind(*parameter, original, storage)?;
                        } else {
                            statements.reserve_item()?;
                            statements
                                .body
                                .push(bool_binding(*parameter, bool_name(*argument)?)?);
                        }
                    }
                    if let Some(RegionLoan::Payload(selector, tag)) = loan {
                        let arms =
                            sum::shape_arms(program, selector.root().shape).ok_or_else(missing)?;
                        let arm = sum::selected(arms, tag).ok_or_else(missing)?;
                        if formals.len() != arm.payload().len() {
                            return Err(missing().into());
                        }
                        for ((slot, shape), field) in formals.iter().zip(arm.payload()) {
                            bounds.poll()?;
                            if slot.site().is_some() || *shape != field.shape() {
                                return Err(missing().into());
                            }
                            let value =
                                selector.payload(tag, field, bounds)?.ok_or_else(missing)?;
                            if !value.has_shape(program, *slot) {
                                return Err(missing().into());
                            }
                            if sum::packed_arms(program, *shape).is_some()
                                || raw_identity_shape(program, *shape).is_some()
                            {
                                packed.bind(*slot, value, storage)?;
                            } else {
                                statements.reserve_item()?;
                                statements.body.push(bool_binding(
                                    *slot,
                                    value.name(value.root().words.start),
                                )?);
                            }
                        }
                    } else {
                        if !formals.is_empty() {
                            return Err(refusal(DiagnosticCode::InvalidProgram).into());
                        }
                        if let Some(RegionLoan::Present(value)) = loan {
                            packed.enter_present(value, storage)?;
                        }
                    }
                    work.push(Work::Return(child, end, aliases));
                    work.push(Work::Body(child.body().iter()));
                    continue;
                }
                Work::Return(child, end, aliases) => {
                    let [value] = child.exit().inputs() else {
                        return Err(refusal(DiagnosticCode::InvalidProgram).into());
                    };
                    statements.reserve_item()?;
                    let value = expression(bool_name(*value)?)?;
                    statements.body.push(match end {
                        RegionEnd::Otherwise => Statement::Otherwise(value),
                        RegionEnd::Close => Statement::EndValueRegion(value),
                    });
                    packed.restore(aliases);
                    continue;
                }
                Work::Case(case) => {
                    let tag = case.tags[case.index];
                    let child = &case.children[case.index];
                    let next = case.index + 1;
                    let more = next < case.tags.len();
                    if work.len().saturating_add(if more { 3 } else { 1 }) > stack_limit {
                        return Err(refusal(DiagnosticCode::InvalidProgram).into());
                    }
                    let name = if case.index == 0 {
                        bool_name(case.output)?
                    } else {
                        case_name(case.output, case.index)
                    };
                    let condition = if more {
                        Some(expression(format!(
                            "{} == {}_i64",
                            case.selector.name(case.selector.root().words.start),
                            tag.position()
                        ))?)
                    } else {
                        None
                    };
                    statements.reserve_item()?;
                    statements
                        .body
                        .push(Statement::BeginValueRegion { name, condition });
                    let end = if more {
                        work.push(Work::CloseCase(case.output, next));
                        work.push(Work::Case(Case {
                            index: next,
                            ..case
                        }));
                        RegionEnd::Otherwise
                    } else {
                        RegionEnd::Close
                    };
                    work.push(Work::Enter(
                        child,
                        end,
                        Some(RegionLoan::Payload(case.selector, tag)),
                    ));
                    continue;
                }
                Work::CloseCase(output, next) => {
                    statements.reserve_item()?;
                    statements
                        .body
                        .push(Statement::EndValueRegion(expression(case_name(
                            output, next,
                        ))?));
                    continue;
                }
            };
            statements.reserve_item()?;
            let outputs = instruction.outputs();
            let binding = |value| {
                let [(output, _)] = outputs else {
                    return Err(missing());
                };
                bool_binding(*output, value)
            };
            let statement = match instruction.operation() {
                Op::Read => {
                    let [(output, _)] = outputs else {
                        return Err(missing().into());
                    };
                    let packed_layout = if program
                        .slot_shape(*output)
                        .and_then(|shape| sum::packed_arms(program, shape))
                        .is_some()
                    {
                        Some(sum::layout(
                            program,
                            *output,
                            plan.manifest(),
                            bounds,
                            missing(),
                        )?)
                    } else if raw_identity_kind(program, *output).is_some() {
                        let mut selected = None;
                        for (representation, site) in plan.manifest() {
                            bounds.poll()?;
                            if representation.site() == instruction.site() {
                                if raw_identity_layout(program, representation, site, bounds)?
                                    .is_some()
                                {
                                    selected = Some(site);
                                }
                                break;
                            }
                        }
                        Some(selected.ok_or_else(|| {
                            Diagnostic::at(DiagnosticCode::MissingMember, instruction.origin())
                        })?)
                    } else {
                        None
                    };
                    if let Some(site) = packed_layout {
                        let range = site.draw.as_ref().ok_or_else(missing)?;
                        let physical = &site.physical;
                        let lanes = physical.slots().lanes();
                        if range.len() != lanes.len() {
                            return Err(missing().into());
                        }
                        let original = sum::Packed {
                            layout: physical,
                            binding: *output,
                            node: 0,
                            logical_shape: None,
                        };
                        for (index, draw) in range.clone().enumerate() {
                            bounds.poll()?;
                            statements.reserve_item()?;
                            statements.body.push(Statement::Let(LetBinding {
                                name: original.name(index),
                                ty: Some(lane_type(lanes[index].domain)),
                                mutable: false,
                                init: Init::Expression(expression(draw_binding(draw))?),
                            }));
                        }
                        packed.bind(*output, original, storage)?;
                        continue;
                    }
                    let mut selected = None;
                    for (representation, site) in plan.manifest() {
                        bounds.poll()?;
                        if representation.site() == instruction.site() {
                            selected = Some((representation, site));
                            break;
                        }
                    }
                    let (representation, site) = selected.ok_or_else(missing)?;
                    let range = site.draw.as_ref().ok_or_else(missing)?;
                    if representation.slots() != [*output] {
                        return Err(missing().into());
                    }
                    if is_integer(program, *output) {
                        let (draw, offset) = integer_offset_layout(program, representation, site)
                            .ok_or_else(missing)?;
                        statements.reserve_item_with_names(6)?;
                        let minimum = offset.minimum();
                        // The material admits the unsigned offset before it is decoded here.
                        let value = match draw.len() {
                            0 => format!("{minimum}_i128"),
                            1 => format!(
                                "({minimum}_i128).wrapping_add_unsigned(({} as u64) as u128)",
                                draw_binding(draw.start)
                            ),
                            2 => {
                                let low = draw_binding(draw.start);
                                let high = draw_binding(draw.start + 1);
                                let joined = Signed128::rust_join(&low, &high);
                                format!("({minimum}_i128).wrapping_add_unsigned({joined} as u128)")
                            }
                            _ => return Err(missing().into()),
                        };
                        int_binding(*output, value)?
                    } else if matches!(
                        program.slot_shape(*output).and_then(|id| program.shape(id)),
                        Some(Shape::Bool)
                    ) {
                        let [lane] = site.physical.slots().lanes() else {
                            return Err(missing().into());
                        };
                        if range.len() != 1 || lane.domain != Domain::Boolean {
                            return Err(missing().into());
                        }
                        binding(draw_binding(range.start))?
                    } else {
                        // The material still draws and validates this original
                        // input. The printer only needs local names
                        // for the slots its supported instructions consume.
                        continue;
                    }
                }
                Op::Const(id) => match program.constant(*id) {
                    Some(Value::Boolean(value)) => binding(value.to_string())?,
                    Some(Value::Integer(value)) => {
                        let [(output, _)] = outputs else {
                            return Err(missing().into());
                        };
                        let value = signed_word(value).ok_or_else(missing)?;
                        int_binding(*output, format!("{value}_i128"))?
                    }
                    _ => return Err(missing().into()),
                },
                Op::Construct(shape) => {
                    let [(output, output_shape)] = outputs else {
                        return Err(missing().into());
                    };
                    if shape != output_shape {
                        return Err(missing().into());
                    }
                    let tag = instruction.constructor_tag().ok_or_else(missing)?;
                    let arms = sum::arms(program, *output).ok_or_else(missing)?;
                    let arm = sum::selected(arms, tag).ok_or_else(missing)?;
                    let site = sum::layout(program, *output, plan.manifest(), bounds, missing())?;
                    if site.draw.is_some() || instruction.inputs().len() != arm.payload().len() {
                        return Err(missing().into());
                    }
                    let original = sum::Packed {
                        layout: &site.physical,
                        binding: *output,
                        node: 0,
                        logical_shape: None,
                    };
                    statements.body.push(Statement::Let(LetBinding {
                        name: original.name(0),
                        ty: Some(LetType::I64),
                        mutable: false,
                        init: Init::Expression(expression(format!("{}_i64", tag.position()))?),
                    }));
                    for (node_index, node) in site.physical.children(0) {
                        bounds.poll()?;
                        let Some(Edge::Payload(candidate, field)) = node.edge else {
                            return Err(missing().into());
                        };
                        let input = if candidate == tag {
                            let index = usize::try_from(node.index).map_err(|_| capacity())?;
                            let declared = arm.payload().get(index).ok_or_else(missing)?;
                            let input = *instruction.inputs().get(index).ok_or_else(missing)?;
                            if declared.name() != field {
                                return Err(missing().into());
                            }
                            Some(input)
                        } else {
                            None
                        };
                        let target = sum::Packed {
                            node: node_index,
                            ..original
                        };
                        let aggregate = if let Some(input) =
                            input.filter(|_| sum::shape_arms(program, node.shape).is_some())
                        {
                            let source = packed.get(input, bounds)?.ok_or_else(missing)?;
                            let actual = program
                                .shape_domain(source.root().shape)
                                .ok_or_else(missing)?;
                            let expected = program.shape_domain(node.shape).ok_or_else(missing)?;
                            if !source.has_shape(program, input)
                                || !actual.try_eq_bounded(expected, bounds, storage)?
                                || !target.shares_geometry(source, bounds)?
                            {
                                return Err(missing().into());
                            }
                            Some(source)
                        } else {
                            None
                        };
                        let words = target.subtree_words().ok_or_else(missing)?;
                        for (offset, position) in words.enumerate() {
                            bounds.poll()?;
                            let domain = site.physical.slots().lanes()[position].domain;
                            let value = match (input, aggregate) {
                                (_, Some(source)) => {
                                    source.name(source.root().words.start + offset)
                                }
                                (Some(input), None) => bool_name(input)?,
                                (None, None) => match domain.primitive() {
                                    Primitive::Boolean => "false".to_owned(),
                                    Primitive::I64 => "0_i64".to_owned(),
                                },
                            };
                            statements.reserve_item()?;
                            statements.body.push(Statement::Let(LetBinding {
                                name: original.name(position),
                                ty: Some(lane_type(domain)),
                                mutable: false,
                                init: Init::Expression(expression(value)?),
                            }));
                        }
                    }
                    packed.bind(*output, original, storage)?;
                    continue;
                }
                Op::Apply(id) => {
                    let Some(Law::Catalog(law)) = program.law(*id) else {
                        return Err(missing().into());
                    };
                    if !matches!(
                        plan.encodings().get(id.ordinal() as usize),
                        Some(Encoding::Exact)
                    ) {
                        return Err(missing().into());
                    }
                    match (law.operation(), instruction.inputs()) {
                        (OperationId::BooleanNot, [operand]) => {
                            binding(format!("!{}", bool_name(*operand)?))?
                        }
                        (
                            operation @ (OperationId::BooleanEq | OperationId::BooleanNe),
                            [left, right],
                        ) => {
                            let comparison = if operation == OperationId::BooleanEq {
                                "=="
                            } else {
                                "!="
                            };
                            binding(format!(
                                "{} {comparison} {}",
                                bool_name(*left)?,
                                bool_name(*right)?
                            ))?
                        }
                        (
                            OperationId::IntegerEq
                            | OperationId::IntegerNe
                            | OperationId::IntegerLt
                            | OperationId::IntegerLe
                            | OperationId::IntegerGt
                            | OperationId::IntegerGe,
                            [left, right],
                        ) => {
                            let checked = law.checked().read().map_err(|_| {
                                Diagnostic::at(DiagnosticCode::InvalidProgram, instruction.origin())
                            })?;
                            let value = super::agreement::expression(
                                checked.identity,
                                &[(i128::MIN, i128::MAX); 2],
                                &int_name(*left)?,
                                &int_name(*right)?,
                            )
                            .ok_or_else(missing)?;
                            binding(value)?
                        }
                        (
                            operation @ (OperationId::UuidEq
                            | OperationId::UuidNe
                            | OperationId::TimestampEq
                            | OperationId::TimestampNe
                            | OperationId::StringEq
                            | OperationId::StringNe),
                            [left, right],
                        ) => {
                            let missing = || {
                                Diagnostic::at(DiagnosticCode::MissingMember, instruction.origin())
                            };
                            let (kind, negate) = match operation {
                                OperationId::UuidEq => (RawIdentityKind::Uuid, false),
                                OperationId::UuidNe => (RawIdentityKind::Uuid, true),
                                OperationId::TimestampEq => (RawIdentityKind::Timestamp, false),
                                OperationId::TimestampNe => (RawIdentityKind::Timestamp, true),
                                OperationId::StringEq => (RawIdentityKind::String, false),
                                OperationId::StringNe => (RawIdentityKind::String, true),
                                _ => return Err(missing().into()),
                            };
                            let left = raw_identity_operand(program, *left, kind, &packed, bounds)?
                                .ok_or_else(missing)?;
                            let right =
                                raw_identity_operand(program, *right, kind, &packed, bounds)?
                                    .ok_or_else(missing)?;
                            let equality = if kind == RawIdentityKind::String {
                                let [(output, _)] = outputs else {
                                    return Err(missing().into());
                                };
                                let name = format!("cg_proof_{}_equal", output.ordinal());
                                let left_range = left.root().words.clone();
                                let right_range = right.root().words.clone();
                                let left_lanes = &left.layout.slots().lanes()[left_range.clone()];
                                let right_lanes =
                                    &right.layout.slots().lanes()[right_range.clone()];
                                if left_lanes.is_empty() || left_lanes.len() != right_lanes.len() {
                                    return Err(missing().into());
                                }
                                // MaterialDraws already admitted UTF-8, length and canonical
                                // tail padding. Compare those original words in their order.
                                // Each leaf has already validated its controller relative to
                                // its own base. Only the two admitted byte ceilings must agree.
                                if left_lanes[0].domain != right_lanes[0].domain {
                                    return Err(missing().into());
                                }
                                for (index, (left_word, right_word)) in
                                    left_range.zip(right_range).enumerate()
                                {
                                    bounds.poll()?;
                                    statements.reserve_item_with_names(5)?;
                                    let left_word = left.name(left_word);
                                    let right_word = right.name(right_word);
                                    let equals = if index == 0 {
                                        format!("{left_word} == {right_word}")
                                    } else {
                                        format!("{name} && {left_word} == {right_word}")
                                    };
                                    statements.body.push(Statement::Let(LetBinding {
                                        name: name.clone(),
                                        ty: Some(LetType::Boolean),
                                        mutable: false,
                                        init: Init::Expression(expression(equals)?),
                                    }));
                                }
                                name
                            } else {
                                format!(
                                    "{} == {} && {} == {}",
                                    left.name(left.root().words.start),
                                    right.name(right.root().words.start),
                                    left.name(left.root().words.start + 1),
                                    right.name(right.root().words.start + 1),
                                )
                            };
                            binding(if negate {
                                format!("!({equality})")
                            } else {
                                equality
                            })?
                        }
                        (OperationId::OptionPresent, [operand]) => {
                            let [(output, _)] = outputs else {
                                return Err(missing().into());
                            };
                            let value = packed
                                .get(*operand, bounds)?
                                .filter(|value| value.has_shape(program, *operand))
                                .ok_or_else(missing)?;
                            let (tag, _) = sum::option_payload(program, value.root().shape)
                                .ok_or_else(missing)?;
                            packed.bind_test(*output, value, storage)?;
                            binding(format!(
                                "{} == {}_i64",
                                value.name(value.root().words.start),
                                tag.position()
                            ))?
                        }
                        (OperationId::OptionValue, [operand]) => {
                            let need_guard = || {
                                Diagnostic::at(DiagnosticCode::MissingMember, instruction.origin())
                            };
                            let value = packed
                                .get(*operand, bounds)?
                                .filter(|value| value.has_shape(program, *operand))
                                .ok_or_else(need_guard)?;
                            if !packed.is_present(value, bounds)? {
                                // A reachable NoneValue stays an original native outcome.
                                // This Boolean artifact cannot represent that outcome.
                                return Err(need_guard().into());
                            }
                            let (tag, field) = sum::option_payload(program, value.root().shape)
                                .ok_or_else(need_guard)?;
                            let payload =
                                value.payload(tag, field, bounds)?.ok_or_else(need_guard)?;
                            let [(output, shape)] = outputs else {
                                return Err(need_guard().into());
                            };
                            if let Some(kind) = raw_identity_shape(program, *shape) {
                                let original_shape = payload.root().shape;
                                let original_domain = program
                                    .shape_domain(original_shape)
                                    .ok_or_else(need_guard)?;
                                let logical_domain =
                                    program.shape_domain(*shape).ok_or_else(need_guard)?;
                                if raw_identity_shape(program, original_shape) != Some(kind)
                                    || program.slot_shape(*output) != Some(*shape)
                                    || !original_domain.try_eq_bounded(
                                        logical_domain,
                                        bounds,
                                        storage,
                                    )?
                                {
                                    return Err(need_guard().into());
                                }
                                packed.bind(
                                    *output,
                                    sum::Packed {
                                        logical_shape: Some(*shape),
                                        ..payload
                                    },
                                    storage,
                                )?;
                                continue;
                            }
                            if !matches!(program.shape(payload.root().shape), Some(Shape::Bool)) {
                                return Err(need_guard().into());
                            }
                            binding(payload.name(payload.root().words.start))?
                        }
                        (OperationId::ControlLet, [_]) => {
                            let ([(output, _)], [child]) = (outputs, instruction.children()) else {
                                return Err(refusal(DiagnosticCode::InvalidProgram).into());
                            };
                            if work.len() == stack_limit {
                                return Err(refusal(DiagnosticCode::InvalidProgram).into());
                            }
                            work.push(Work::Enter(child, RegionEnd::Close, None));
                            Statement::BeginValueRegion {
                                name: bool_name(*output)?,
                                condition: None,
                            }
                        }
                        _ => return Err(missing().into()),
                    }
                }
                Op::Branch => {
                    let ([condition], [(output, _)], [taken, alternate]) =
                        (instruction.inputs(), outputs, instruction.children())
                    else {
                        return Err(refusal(DiagnosticCode::InvalidProgram).into());
                    };
                    if work.len().saturating_add(2) > stack_limit {
                        return Err(refusal(DiagnosticCode::InvalidProgram).into());
                    }
                    work.push(Work::Enter(alternate, RegionEnd::Close, None));
                    let present = packed.tested(*condition, bounds)?.map(RegionLoan::Present);
                    work.push(Work::Enter(taken, RegionEnd::Otherwise, present));
                    Statement::BeginValueRegion {
                        name: bool_name(*output)?,
                        condition: Some(expression(bool_name(*condition)?)?),
                    }
                }
                Op::Switch(tags) => {
                    let ([selector], [(output, _)]) = (instruction.inputs(), outputs) else {
                        return Err(missing().into());
                    };
                    let original = packed.get(*selector, bounds)?.ok_or_else(missing)?;
                    let arms = sum::arms(program, *selector).ok_or_else(missing)?;
                    let children = instruction.children();
                    if !original.has_shape(program, *selector)
                        || tags.is_empty()
                        || tags.len() != children.len()
                        || tags.len() != arms.len()
                        || work.len() == stack_limit
                    {
                        return Err(missing().into());
                    }
                    for tag in tags.iter() {
                        bounds.poll()?;
                        sum::selected(arms, *tag).ok_or_else(missing)?;
                    }
                    work.push(Work::Case(Case {
                        selector: original,
                        output: *output,
                        tags,
                        children,
                        index: 0,
                    }));
                    continue;
                }
                Op::Require => {
                    let [condition] = instruction.inputs() else {
                        return Err(missing().into());
                    };
                    Statement::Assume {
                        condition: expression(bool_name(*condition)?)?,
                    }
                }
                Op::Cover(role) => {
                    let [condition] = instruction.inputs() else {
                        return Err(missing().into());
                    };
                    if cover.is_some() {
                        return Err(refusal(DiagnosticCode::DuplicateMember).into());
                    }
                    let value = bool_name(*condition)?;
                    let (condition, message) = match role {
                        CoverRole::PremiseTruth => (value, PREMISE),
                        CoverRole::AssertionReached(id) if *id == self.goal.goal() => {
                            (format!("Some({value}).is_some()"), FEASIBILITY)
                        }
                        CoverRole::AssertionReached(_) => return Err(missing().into()),
                    };
                    cover = Some((
                        Cover {
                            condition: expression(format!(
                                "!{ASSERTION_SELECTOR} && ({condition})"
                            ))?,
                            message: message.to_owned(),
                        },
                        *role,
                    ));
                    Statement::CoverHere
                }
                Op::Assert(id) if *id == goal.evidence().goal() => {
                    if assertion || instruction.inputs() != [goal.condition()] {
                        return Err(refusal(DiagnosticCode::InvalidProgram).into());
                    }
                    assertion = true;
                    let value = bool_name(goal.condition())?;
                    let condition = match goal.kind() {
                        GoalKind::Truth => value,
                        // The operations printed here are total
                        // after physical validity checks. The selected value
                        // is already bound when its completion is asserted.
                        GoalKind::Definedness => format!("Some({value}).is_some()"),
                    };
                    Statement::Assert {
                        condition: expression(format!("!{ASSERTION_SELECTOR} || ({condition})"))?,
                        message: ASSERTION.to_owned(),
                    }
                }
                _ => return Err(missing().into()),
            };
            statements.body.push(statement);
        }
        if !assertion {
            return Err(missing().into());
        }
        let (cover, cover_role) = cover.ok_or_else(missing)?;
        let spec = HarnessSpec::new_without_oracle(
            LABEL.to_owned(),
            self.path.clone(),
            ProofKind::Proof,
            std::mem::take(&mut statements.body),
            vec![cover],
            self.unwind,
            self.solver,
        )
        .map_err(|_| refusal(DiagnosticCode::InvalidProgram))?;
        let (rust, source) = render::render_with_material(
            &spec,
            program.original(),
            (bounds, storage),
            |mut writer| {
                plan.write_draws(&mut writer).map_err(|error| match error {
                    MaterialError::Proof(ProofRefusal::Stopped(stop)) => {
                        ProofRefusal::Stopped(stop)
                    }
                    _ => missing().into(),
                })
            },
        )?;
        let checks = program_checks(&rust.contents, cover_role, bounds)?
            .ok_or_else(|| refusal(DiagnosticCode::InvalidProgram))?;
        bounds.poll()?;
        Ok(EmittedProgram {
            goal: self.goal,
            rust,
            checks,
            source,
        })
    }
}

const LABEL: &str = "checked proof program";
const ASSERTION: &str = "the selected checked proof assertion holds";
const ASSERTION_SELECTOR: &str = "cg_selected_assertion";
const FEASIBILITY: &str = "the original proof goal has a reachable input";
const PREMISE: &str = "the original precondition is true for an admitted input";

fn program_checks(
    source: &str,
    cover_role: CoverRole,
    bounds: &filament_exact::Bounds,
) -> Result<Option<ProgramChecks>, Stop> {
    let cover_message = match cover_role {
        CoverRole::PremiseTruth => PREMISE,
        CoverRole::AssertionReached(_) => FEASIBILITY,
    };
    let mut assertion = None;
    let mut cover = None;
    for (position, line) in source.lines().enumerate() {
        bounds.poll()?;
        let Some((expression, message)) = line
            .trim()
            .strip_suffix("\");")
            .and_then(|line| line.rsplit_once(", \""))
        else {
            continue;
        };
        let check = if expression.starts_with("assert!(") && message == ASSERTION {
            &mut assertion
        } else if expression.starts_with("kani::cover!(") && message == cover_message {
            &mut cover
        } else {
            continue;
        };
        let line = u32::try_from(position)
            .ok()
            .and_then(|position| position.checked_add(1))
            .ok_or_else(capacity)?;
        if check.replace(line).is_some() {
            return Ok(None);
        }
    }
    let (Some(assertion_line), Some(cover_line)) = (assertion, cover) else {
        return Ok(None);
    };
    let ordered = match cover_role {
        CoverRole::PremiseTruth => assertion_line.checked_add(1) == Some(cover_line),
        CoverRole::AssertionReached(_) => cover_line.checked_add(1) == Some(assertion_line),
    };
    Ok(ordered.then_some(ProgramChecks {
        assertion_line,
        cover_line,
        cover_role,
    }))
}

fn boolean_name(program: &Program<'_>, slot: Slot) -> Option<String> {
    let shape = program.slot_shape(slot)?;
    matches!(program.shape(shape), Some(Shape::Bool))
        .then(|| format!("cg_proof_{}", slot.ordinal()))
}

fn is_integer(program: &Program<'_>, slot: Slot) -> bool {
    matches!(
        program
            .slot_shape(slot)
            .and_then(|shape| program.shape(shape)),
        Some(Shape::Scalar(ScalarLaw::Integral(_)))
    )
}

fn integer_offset_layout<'plan>(
    program: &Program<'_>,
    representation: &Representation,
    site: &'plan SiteLayout,
) -> Option<(&'plan Range<usize>, &'plan IntegerOffset)> {
    let [slot] = representation.slots() else {
        return None;
    };
    let [root] = site.physical.nodes() else {
        return None;
    };
    let range = site.draw.as_ref()?;
    let offset = root.integer_offset()?;
    (slot.site() == Some(representation.site())
        && program.slot_shape(*slot) == Some(root.shape)
        && root.activity == Activity::Always
        && offset.words() == (0..range.len())
        && range.len() == site.physical.slots().lanes().len())
    .then_some((range, offset))
}

fn case_name(output: Slot, index: usize) -> String {
    format!("cg_proof_{}_case_{index}", output.ordinal())
}

fn lane_type(domain: Domain) -> LetType {
    match domain.primitive() {
        Primitive::Boolean => LetType::Boolean,
        Primitive::I64 => LetType::I64,
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum RawIdentityKind {
    Uuid,
    Timestamp,
    String,
}

fn raw_identity_kind(program: &Program<'_>, slot: Slot) -> Option<RawIdentityKind> {
    raw_identity_shape(program, program.slot_shape(slot)?)
}

fn raw_identity_shape(
    program: &Program<'_>,
    shape: fsl_proof_ir::term::ShapeId,
) -> Option<RawIdentityKind> {
    match program.shape(shape)? {
        Shape::Scalar(ScalarLaw::Uuid) => Some(RawIdentityKind::Uuid),
        Shape::Scalar(ScalarLaw::Timestamp) => Some(RawIdentityKind::Timestamp),
        Shape::Seq { .. } if matches!(program.shape_domain(shape), Some(ValueType::String)) => {
            Some(RawIdentityKind::String)
        }
        _ => None,
    }
}

#[derive(Clone, Copy)]
struct PlaybackDraw {
    start: usize,
    end: usize,
    first_word_maximum: Option<i64>,
}

impl PlaybackDraw {
    fn playback_bounds(self, position: usize) -> (i64, i64) {
        match self.first_word_maximum {
            Some(limit) if position == self.start => (0, limit),
            _ => (i64::MIN, i64::MAX),
        }
    }
}

fn raw_identity_layout<'plan>(
    program: &Program<'_>,
    representation: &Representation,
    site: &'plan SiteLayout,
    bounds: &filament_exact::Bounds,
) -> Result<Option<PlaybackDraw>, Stop> {
    let [slot] = representation.slots() else {
        return Ok(None);
    };
    let (Some(kind), [root], Some(range)) = (
        raw_identity_kind(program, *slot),
        site.physical.nodes(),
        site.draw.as_ref(),
    ) else {
        return Ok(None);
    };
    let lanes = site.physical.slots().lanes();
    if slot.site() != Some(representation.site())
        || program.slot_shape(*slot) != Some(root.shape)
        || root.parent.is_some()
        || root.edge.is_some()
        || root.subtree_end != 1
        || root.words != (0..lanes.len())
        || root.presence_kind != Presence::Required
        || root.presence.is_some()
        || root.available.is_some()
        || root.activity != Activity::Always
        || range.len() != lanes.len()
    {
        return Ok(None);
    }
    Ok(
        raw_identity_code(&site.physical, root, kind, bounds)?.map(|string_byte_limit| {
            PlaybackDraw {
                start: range.start,
                end: range.end,
                first_word_maximum: string_byte_limit,
            }
        }),
    )
}

fn raw_identity_code(
    layout: &filament_codegen_core::core::proof_material::FiniteLayout,
    node: &filament_codegen_core::core::proof_material::NodeLayout,
    kind: RawIdentityKind,
    bounds: &filament_exact::Bounds,
) -> Result<Option<Option<i64>>, Stop> {
    let base = node.words.start;
    let Some([first, rest @ ..]) = layout.slots().lanes().get(node.words.clone()) else {
        return Ok(None);
    };
    let Domain::Unsigned {
        minimum: 0,
        maximum,
    } = first.domain
    else {
        return Ok(None);
    };
    if first.activity != node.activity {
        return Ok(None);
    }
    let string_byte_limit = match kind {
        RawIdentityKind::String => {
            let Ok(limit) = i64::try_from(maximum) else {
                return Ok(None);
            };
            if Some(rest.len()) != usize::try_from(maximum.div_ceil(8)).ok() {
                return Ok(None);
            }
            for (index, lane) in rest.iter().enumerate() {
                bounds.poll()?;
                let offset = index as u64 * 8;
                if lane.domain
                    != (Domain::PackedBytes {
                        length: base,
                        offset,
                    })
                    || lane.activity
                        != (Activity::When {
                            controller: base,
                            minimum: offset + 1,
                            maximum,
                        })
                {
                    return Ok(None);
                }
            }
            Some(limit)
        }
        RawIdentityKind::Uuid | RawIdentityKind::Timestamp => {
            let [last] = rest else { return Ok(None) };
            let expected = if kind == RawIdentityKind::Uuid {
                first.domain
            } else {
                Domain::SignedHigh {
                    low: base,
                    minimum: i128::MIN,
                    maximum: i128::MAX,
                }
            };
            if maximum != u64::MAX || last.domain != expected || last.activity != node.activity {
                return Ok(None);
            }
            None
        }
    };
    Ok(Some(string_byte_limit))
}

fn playback_draw<'plan>(
    program: &Program<'_>,
    position: usize,
    manifest: impl Iterator<Item = (&'plan Representation, &'plan SiteLayout)>,
    bounds: &filament_exact::Bounds,
) -> Result<Option<PlaybackDraw>, Stop> {
    for (representation, site) in manifest {
        bounds.poll()?;
        if site
            .draw
            .as_ref()
            .is_some_and(|draw| draw.contains(&position))
        {
            if let Some((range, offset)) = integer_offset_layout(program, representation, site) {
                return Ok(Some(PlaybackDraw {
                    start: range.start,
                    end: range.end,
                    first_word_maximum: i64::try_from(offset.maximum_offset()).ok(),
                }));
            }
            if let Some(draw) = raw_identity_layout(program, representation, site, bounds)? {
                return Ok(Some(draw));
            }
            let [slot] = representation.slots() else {
                return Ok(None);
            };
            let Some(range) = &site.draw else {
                return Ok(None);
            };
            let physical = &site.physical;
            let Some(root) = physical.nodes().first() else {
                return Ok(None);
            };
            if slot.site() != Some(representation.site())
                || program.slot_shape(*slot) != Some(root.shape)
                || sum::packed_arms(program, root.shape).is_none()
            {
                return Ok(None);
            }
            // emit() has authenticated the enclosing payload edges and activity.
            for node in physical.nodes() {
                bounds.poll()?;
                if node.words.contains(&(position - range.start)) {
                    let Some(kind) = raw_identity_shape(program, node.shape) else {
                        return Ok(None);
                    };
                    return Ok(raw_identity_code(physical, node, kind, bounds)?.map(
                        |string_byte_limit| PlaybackDraw {
                            start: range.start + node.words.start,
                            end: range.start + node.words.end,
                            first_word_maximum: string_byte_limit,
                        },
                    ));
                }
            }
            return Ok(None);
        }
    }
    Ok(None)
}

fn raw_identity_operand<'plan>(
    program: &Program<'_>,
    slot: Slot,
    kind: RawIdentityKind,
    packed: &sum::Bindings<'plan>,
    bounds: &filament_exact::Bounds,
) -> Result<Option<sum::Packed<'plan>>, Stop> {
    Ok(packed.get(slot, bounds)?.filter(|value| {
        value.has_shape(program, slot) && raw_identity_kind(program, slot) == Some(kind)
    }))
}
