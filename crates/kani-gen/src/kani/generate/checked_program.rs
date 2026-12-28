//! Print a sealed proof member with the current Kani harness renderer.

use std::marker::PhantomData;

use filament_codegen_core::core::{
    artifact::Artifact,
    identity::HarnessPath,
    physical_layout::Domain,
    proof_material::{KaniMaterial, MaterialError, draw_binding},
};
use filament_exact::Value;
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
    /// The selected proof member's original goal identity.
    pub goal: EvidenceIdentity,
    /// The Rust artifact for the existing ordered Kani harness record.
    pub rust: Artifact,
}

/// Draw syntax produced by the material's checked physical layout.
#[derive(Clone, Debug)]
pub(super) struct MaterialDraws(String);

impl MaterialDraws {
    pub(super) fn as_str(&self) -> &str {
        &self.0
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
        let (bounds, _) = plan.execution_scope();
        bounds.poll()?;
        let refusal = |code| Diagnostic::at(code, program.original());
        if program.id() != plan.program() {
            return Err(refusal(DiagnosticCode::ForeignOwner).into());
        }
        let goal = program
            .goals()
            .find(|goal| goal.evidence() == self.goal)
            .ok_or_else(|| refusal(DiagnosticCode::ForeignOwner))?;
        let missing = || refusal(DiagnosticCode::MissingMember);
        if program.operation().is_some()
            || goal.kind() != GoalKind::Truth
            || program.blocks().len() != 1
        {
            return Err(missing().into());
        }
        let block = &program.blocks()[program.entry().ordinal() as usize];
        if !block.params().is_empty()
            || !matches!(block.exit().operation(), Op::Return)
            || !block.exit().inputs().is_empty()
        {
            return Err(refusal(DiagnosticCode::InvalidProgram).into());
        }
        let mut body = Vec::new();
        let mut draws = String::new();
        plan.write_draws(&mut draws).map_err(|error| match error {
            MaterialError::Proof(ProofRefusal::Stopped(stop)) => ProofRefusal::Stopped(stop),
            _ => missing().into(),
        })?;
        body.push(Statement::MaterialDraws(MaterialDraws(draws)));
        let mut assertion = false;
        let mut covers = Vec::new();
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
                    let (representation, site) = plan
                        .manifest()
                        .find(|(representation, _)| representation.site() == instruction.site())
                        .ok_or_else(missing)?;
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
                    covers.push(Cover {
                        condition: expression(bool_name(*condition)?)?,
                        message: "the original proof goal has a reachable input".to_owned(),
                    });
                    Statement::CoverHere
                }
                Op::Assert(id) if *id == goal.evidence().goal() => {
                    if assertion || instruction.inputs() != [goal.condition()] {
                        return Err(refusal(DiagnosticCode::InvalidProgram).into());
                    }
                    assertion = true;
                    Statement::Assert {
                        condition: expression(bool_name(goal.condition())?)?,
                        message: "the selected checked proof assertion holds".to_owned(),
                    }
                }
                _ => return Err(missing().into()),
            };
            body.push(statement);
        }
        if !assertion || covers.len() != 1 {
            return Err(missing().into());
        }
        let spec = HarnessSpec::new_without_oracle(
            "checked proof program".to_owned(),
            self.path.clone(),
            ProofKind::Proof,
            body,
            covers,
            self.unwind,
            self.solver,
        )
        .map_err(|_| refusal(DiagnosticCode::InvalidProgram))?;
        let rust = render::render(&spec).map_err(|_| refusal(DiagnosticCode::InvalidProgram))?;
        bounds.poll()?;
        Ok(EmittedProgram {
            goal: self.goal,
            rust,
        })
    }
}

fn boolean_name(program: &Program<'_>, slot: Slot) -> Option<String> {
    let shape = program.slot_shape(slot)?;
    matches!(program.shape(shape), Some(Shape::Bool))
        .then(|| format!("cg_proof_{}", slot.ordinal()))
}
