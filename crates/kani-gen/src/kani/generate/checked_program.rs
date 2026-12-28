//! Print a sealed proof member with the current Kani harness renderer.

use std::marker::PhantomData;

use filament_codegen_core::core::{
    artifact::Artifact,
    identity::HarnessPath,
    physical_layout::Domain,
    proof_material::{draw_binding, KaniMaterial, MaterialError},
};
use filament_exact::{length_amount, Needed, PhysicalStop, Stop, StorageLease, Value};
use fsl_proof_ir::{
    goal::{EvidenceIdentity, GoalKind},
    law::{Law, OperationId},
    shape::Shape,
    term::{
        Diagnostic, DiagnosticCode, Emit, Encoding, Material, MemberSource, Op, PhysicalPlan,
        Program, ProofRefusal, Slot,
    },
};
use ix_trace_rs::implements;

use super::{
    render,
    spec::{Cover, ExprText, HarnessSpec, Init, LetBinding, LetType, ProofKind, Statement},
};
use crate::kani::abi::{KaniSolver, KaniUnwind};

/// The syntax artifact and the checked goal from which it was rendered.
pub struct EmittedProgram {
    goal: EvidenceIdentity,
    rust: Artifact,
    _source: StorageLease,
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
}

/// The shared Kani emitter over the planner's exact admitted material.
pub struct KaniProgramEmitter<'plan, 'source, Job, Snapshot, Abi> {
    goal: EvidenceIdentity,
    path: HarnessPath,
    unwind: KaniUnwind,
    solver: KaniSolver,
    plan: PhantomData<KaniMaterial<'plan, 'source, Job, Snapshot, Abi>>,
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

impl<'plan, 'source, Job, Snapshot, Abi> Emit
    for KaniProgramEmitter<'plan, 'source, Job, Snapshot, Abi>
where
    Job: MemberSource<'source, Snapshot, Abi>,
{
    type Out = EmittedProgram;
    type Plan = KaniMaterial<'plan, 'source, Job, Snapshot, Abi>;

    #[implements("FR-015-AC-191", "FR-015-AC-192", "FR-015-AC-193")]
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
        if program.blocks().len() != 1 {
            return Err(missing().into());
        }
        let block = &program.blocks()[program.entry().ordinal() as usize];
        if !block.params().is_empty()
            || !matches!(block.exit().operation(), Op::Return)
            || !block.exit().inputs().is_empty()
        {
            return Err(refusal(DiagnosticCode::InvalidProgram).into());
        }
        let capacity = || {
            Stop::Physical(PhysicalStop::Capacity {
                requested: Needed::Unrepresentable,
            })
        };
        let count = block.body().len().checked_add(1).ok_or_else(capacity)?;
        let slot_name_bytes = "cg_proof_".len() + u32::MAX.ilog10() as usize + 1;
        // The straight-line statements hold at most a destination and one
        // operand name. Assertion and cover text have one fixed message each.
        let item = std::mem::size_of::<Statement>() + 2 * slot_name_bytes + '!'.len_utf8();
        let scratch_bytes = count
            .checked_mul(item)
            .and_then(|body| {
                body.checked_add(
                    std::mem::size_of::<Cover>()
                        + ASSERTION.len()
                        + FEASIBILITY.len()
                        + LABEL.len(),
                )
            })
            .ok_or_else(capacity)?;
        let _syntax = storage.reserve(length_amount(scratch_bytes))?;
        let mut body = Vec::new();
        body.try_reserve_exact(count).map_err(|_| {
            Stop::Physical(PhysicalStop::Allocation {
                requested_bytes: count * std::mem::size_of::<Statement>(),
            })
        })?;
        body.push(Statement::MaterialDraws);
        let mut assertion = false;
        let mut cover = None;
        let bool_name = |slot| boolean_name(program, slot).ok_or_else(missing);
        let expression =
            |text| ExprText::new(text).map_err(|_| refusal(DiagnosticCode::InvalidProgram));
        for instruction in block.body() {
            bounds.poll()?;
            let outputs = instruction.outputs();
            let binding = |value| {
                let [(output, _)] = outputs else {
                    return Err(missing());
                };
                Ok(Statement::Let(LetBinding {
                    name: bool_name(*output)?,
                    ty: Some(LetType::Boolean),
                    mutable: false,
                    init: Init::Expression(expression(value)?),
                }))
            };
            let statement = match instruction.operation() {
                Op::Read => {
                    let [(output, _)] = outputs else {
                        return Err(missing().into());
                    };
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
                    let [lane] = site.physical.slots().lanes() else {
                        return Err(missing().into());
                    };
                    if range.len() != 1
                        || representation.slots() != [*output]
                        || lane.domain != Domain::Boolean
                    {
                        return Err(missing().into());
                    }
                    binding(draw_binding(range.start))?
                }
                Op::Const(id) => {
                    let Some(Value::Boolean(value)) = program.constant(*id) else {
                        return Err(missing().into());
                    };
                    binding(value.to_string())?
                }
                Op::Apply(id) => {
                    let (Some(Law::Catalog(law)), [operand]) =
                        (program.law(*id), instruction.inputs())
                    else {
                        return Err(missing().into());
                    };
                    if law.operation() != OperationId::BooleanNot
                        || !matches!(
                            plan.encodings().get(id.ordinal() as usize),
                            Some(Encoding::Exact)
                        )
                    {
                        return Err(missing().into());
                    }
                    binding(format!("!{}", bool_name(*operand)?))?
                }
                Op::Require => {
                    let [condition] = instruction.inputs() else {
                        return Err(missing().into());
                    };
                    Statement::Assume {
                        condition: expression(bool_name(*condition)?)?,
                    }
                }
                Op::Cover => {
                    let [condition] = instruction.inputs() else {
                        return Err(missing().into());
                    };
                    if cover.is_some() {
                        return Err(refusal(DiagnosticCode::DuplicateMember).into());
                    }
                    cover = Some(Cover {
                        condition: expression(bool_name(*condition)?)?,
                        message: FEASIBILITY.to_owned(),
                    });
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
                        // This printer admits only total Boolean operations
                        // after physical validity checks. The selected value
                        // is already bound when its completion is asserted.
                        GoalKind::Definedness => format!("Some({value}).is_some()"),
                    };
                    Statement::Assert {
                        condition: expression(condition)?,
                        message: ASSERTION.to_owned(),
                    }
                }
                _ => return Err(missing().into()),
            };
            body.push(statement);
        }
        if !assertion {
            return Err(missing().into());
        }
        let cover = cover.ok_or_else(missing)?;
        let spec = HarnessSpec::new_without_oracle(
            LABEL.to_owned(),
            self.path.clone(),
            ProofKind::Proof,
            body,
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
        bounds.poll()?;
        Ok(EmittedProgram {
            goal: self.goal,
            rust,
            _source: source,
        })
    }
}

const LABEL: &str = "checked proof program";
const ASSERTION: &str = "the selected checked proof assertion holds";
const FEASIBILITY: &str = "the original proof goal has a reachable input";

fn boolean_name(program: &Program<'_>, slot: Slot) -> Option<String> {
    let shape = program.slot_shape(slot)?;
    matches!(program.shape(shape), Some(Shape::Bool))
        .then(|| format!("cg_proof_{}", slot.ordinal()))
}
