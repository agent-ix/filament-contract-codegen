// SPDX-License-Identifier: AGPL-3.0-or-later

use std::{num::NonZeroU64, time::Duration};

use filament_codegen_core::core::{
    physical_layout::{Domain, Word},
    proof_material::{
        prepare, Invocation, KaniMaterial, MaterialError, MemberOrigin, RuleKind, SourceReadTypes,
        SourceSelection,
    },
};
use filament_codegen_kani_gen::kani::{
    abi::{KaniSolver, KaniUnwind},
    generate::checked_program::KaniProgramEmitter,
    identity::ProofCeilings,
};
use filament_contract_model::{CheckedPackageV2, SelectedExactIdentities};
use filament_exact::{Integer, NodeKey, PopulationId, QuantityCarrier, Rational, Value, ValueType};
use fsl_proof_ir::{
    goal::GoalValue,
    law::{Law, OperationId},
    shape::{AdmittedUnitWorld, Declarations, DomainSite, Nominal, ReferenceDomain},
    term::{Bounds, DiagnosticCode, Eval, Op, ProofRefusal},
};
use ix_trace_rs::trace;

use super::{checked_function_job, harness_path, model, with_imported_model};

struct QuantityDeclarations<'a> {
    identities: &'a SelectedExactIdentities,
    units: &'a AdmittedUnitWorld<'a>,
}

impl<'a> Declarations<'a> for QuantityDeclarations<'a> {
    fn exact_identities(&self) -> &SelectedExactIdentities {
        self.identities
    }

    fn quantity_scope(&self, package: &'a CheckedPackageV2) -> Option<&'a AdmittedUnitWorld<'a>> {
        self.units.belongs_to(package).then_some(self.units)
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
#[trace("FR-060-AC-1")]
fn checked_quantity_conversion_replays_on_original_carriers_and_refuses_emission() {
    with_imported_model(
        model(),
        r#"profile proof_value = "filament.value.complete/v1";"#,
        r#"dimension Length;
        unit metre : Length = rational(1, 1);
        unit kilometre : Length = rational(1000, 1) * metre;
        function convert_distance using proof_value(distance: Quantity<kilometre, Int[1, 2]>):
            Quantity<metre, Int[1000, 2000]> pure {
            convert<Quantity<metre, Int[1000, 2000]>>(distance)
        }"#,
        1 << 26,
        |bare, _, _, bounds, storage| {
            let rule = RuleKind::Function;
            let (original, job, obligation) =
                checked_function_job(bare, "convert_distance", rule, bounds, storage);
            let units = bare.admitted_unit_world(bounds, storage).unwrap();
            let declarations = QuantityDeclarations {
                identities: bare.identities().unwrap(),
                units: &units,
            };
            let scope = Bounds::admit(Box::new([]), Box::new([]), 0, None).unwrap();
            let invocation = Invocation::<(), ()>::InputsOnly;
            let types = SourceReadTypes::project(
                SourceSelection {
                    origin: MemberOrigin::Function(original),
                    original,
                    rule,
                    scope: &scope,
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
            let conversion = program
                .site_instructions()
                .find(|instruction| {
                    matches!(instruction.operation(), Op::Apply(id)
                        if matches!(program.law(*id), Some(Law::Catalog(law))
                            if law.operation() == OperationId::QuantityConvert))
                })
                .expect("the authored conversion reaches the checked Program");
            let ([input], [(output, _)]) = (conversion.inputs(), conversion.outputs()) else {
                panic!("conversion retains its original operand and result slots");
            };
            let [input_site] = program.read_site_ids() else {
                panic!("the function draws one original Quantity");
            };
            assert_eq!(input.site(), Some(*input_site));
            let output_site = output.site().unwrap();
            let carried_domain = |site| match program.site(site).unwrap().read().domain() {
                ValueType::CarriedQuantity(domain) => domain,
                _ => panic!("the checked site retains its declared carrier"),
            };
            let source = carried_domain(*input_site);
            let target = carried_domain(output_site);
            assert_ne!(source.unit(), target.unit());
            for (carrier, lower, upper) in [
                (source.carrier(), 1_i64, 2_i64),
                (target.carrier(), 1000_i64, 2000_i64),
            ] {
                let QuantityCarrier::Integer { domain, .. } = carrier else {
                    panic!("the authored carrier is an integer interval");
                };
                assert_eq!(domain.lower(), &Integer::from(lower));
                assert_eq!(domain.upper(), &Integer::from(upper));
            }

            let plan = material.plan();
            let draws: Vec<_> = plan
                .draw_lanes()
                .map(|(index, lane)| (index, lane.domain))
                .collect();
            assert_eq!(
                draws,
                [(
                    0,
                    Domain::Signed {
                        minimum: 1,
                        maximum: 2
                    }
                )]
            );
            let excess = [Word::I64(3)];
            assert!(matches!(
                plan.validate_playback(&excess),
                Err(MaterialError::SiteLayout { site, .. }) if site == *input_site
            ));
            for (input, output) in [(1, 1000_i64), (2, 2000_i64)] {
                let words = [Word::I64(input)];
                let playback = plan.validate_playback(&words).unwrap();
                let result = goal
                    .evaluate(|site, _| {
                        let value = plan.reify_draw(program, site, playback).unwrap();
                        let Value::Quantity(distance) = &value else {
                            panic!("playback restores the original Quantity");
                        };
                        assert_eq!(distance.unit(), source.unit());
                        Eval::Val(value, ())
                    })
                    .unwrap();
                let Eval::Val(GoalValue::Defined(Value::Quantity(distance)), ()) = result else {
                    panic!("native conversion produces its declared Quantity result");
                };
                assert_eq!(distance.unit(), target.unit());
                let expected =
                    Rational::from_parts(&Integer::from(output), &Integer::one(), bounds, storage)
                        .unwrap();
                assert_eq!(distance.magnitude(), &expected);
            }

            let mut emitter = KaniProgramEmitter::new(
                goal.evidence(),
                harness_path(),
                KaniUnwind::Explicit(1),
                KaniSolver::Cadical,
            );
            let result = emitter.emit_harness(
                &material,
                &job,
                obligation,
                ProofCeilings {
                    memory_bytes: NonZeroU64::new(16_000_000_000).unwrap(),
                    wall_clock: Duration::from_secs(300),
                },
            );
            assert!(matches!(result, Err(ProofRefusal::Admission(refusal))
                if refusal.code() == DiagnosticCode::MissingMember
                    && refusal.original().is_some_and(|site| site.node() == original.node())));
        },
    );
}
