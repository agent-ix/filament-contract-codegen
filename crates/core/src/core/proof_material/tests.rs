// SPDX-License-Identifier: AGPL-3.0-or-later

use filament_contract_model::{
    CheckedOccurrenceRole, CheckedPackageEvidence, CheckedPackageReadLimits, CheckedPackageV2,
    CheckedPackageV2ReadResult, SelectedExactIdentities,
};
use filament_exact::{Cancel, NodeKey, PopulationId, StorageClass, ValueLimits, ValueType};
use fsl_foundation::exec::{Exec, StorageOwner};
use fsl_proof_ir::shape::{DomainSite, Nominal, ReferenceDomain};
use ix_trace_rs::trace;

use super::*;
use crate::core::fsl_replay::{
    compile_admitted, CompileRequest, CompileUnit, DependencyInput, ReplayLimits, StageLimits,
};

#[path = "native_tests.rs"]
mod native_tests;
#[path = "scalar_matrix_tests.rs"]
mod scalar_matrix_tests;

struct NativeDeclarations(SelectedExactIdentities);

impl<'a> Declarations<'a> for NativeDeclarations {
    fn exact_identities(&self) -> &SelectedExactIdentities {
        &self.0
    }

    fn nominal(&self, _key: &NodeKey) -> Option<Nominal<'a>> {
        None
    }

    fn reference(
        &self,
        _site: DomainSite<'_, 'a>,
    ) -> Result<Option<ReferenceDomain<'a>>, ProofRefusal<'a>> {
        Ok(None)
    }

    fn population(
        &self,
        _site: DomainSite<'_, 'a>,
    ) -> Result<Option<(&'a ValueType, &'a PopulationId)>, ProofRefusal<'a>> {
        Ok(None)
    }
}

fn compiled_function(
    source: &str,
    bounds: &Bounds,
    storage: &StorageBudget,
) -> Box<CheckedPackageV2> {
    let exec = Exec::route_root(bounds, StorageOwner::new(storage.clone(), "test.physical"));
    let emitted = compile_admitted(
        CompileRequest::new(
            CompileUnit {
                source: fsl_foundation::SourceIdentity::new("test", "material.native"),
                package_name: "material".to_owned(),
                path: "material.native",
                bytes: source.as_bytes(),
            },
            &fsl_model_intake::ModelPackageInput::new(),
            &DependencyInput::default(),
            StageLimits::default(),
            ReplayLimits::default(),
        ),
        &exec,
    )
    .expect("the original FSL function compiles");
    let mut evidence = CheckedPackageEvidence::new();
    evidence.support_feature("filament.value.complete/v1");
    match CheckedPackageV2::read(
        emitted.package().bytes(),
        CheckedPackageReadLimits::bounded(),
        &evidence,
    ) {
        CheckedPackageV2ReadResult::Admitted(package) => package,
        refused => panic!("the original checked package is admitted: {refused:?}"),
    }
}

#[trace("FR-060-AC-1", "FR-025-AC-24")]
#[test]
fn checked_function_layout_emission_and_playback_share_the_original_read() {
    let bounds = Bounds::new(
        ValueLimits {
            integer_bits: 4096,
            decimal_digits: 4096,
            scale_expansion: 4096,
            text_input_bytes: 1 << 20,
            text_scalars: 1 << 20,
            normalized_scalars: 1 << 20,
            unit_edges: 1 << 20,
            value_occurrences: 1 << 20,
        },
        Cancel::default(),
    );
    let storage = StorageBudget::new(StorageClass::Workspace, 1 << 24);
    let source = concat!(
        "language \"ix:native\" edition \"1-draft\";\n",
        "profile v = \"filament.value.complete/v1\";\n",
        "function choose using v(flag: Boolean): Boolean pure { if flag then true else false }\n",
    );
    let package = compiled_function(source, &bounds, &storage);
    let declaration = package
        .resolved_graph()
        .nodes
        .iter()
        .find(|node| {
            node.declaration
                .as_ref()
                .is_some_and(|decl| decl.qualified_name == [Box::<str>::from("choose")])
        })
        .expect("original function declaration");
    let selected = declaration
        .occurrences
        .iter()
        .find(|occurrence| occurrence.role == CheckedOccurrenceRole::Declaration)
        .expect("original declaration occurrence");
    let original = Occurrence::from_checked(&package, &declaration.node_id, selected).unwrap();
    let scope = ProofBounds::admit(Box::new([]), Box::new([]), 0, None).unwrap();
    let invocation = Invocation::<(), ()>::InputsOnly;
    let declarations = NativeDeclarations(SelectedExactIdentities::default());
    let types = SourceReadTypes::project(
        SourceSelection {
            original,
            origin: MemberOrigin::Function(original),
            rule: RuleKind::Function,
            scope: &scope,
            invocation: &invocation,
        },
        &declarations,
        &bounds,
        &storage,
    )
    .expect("the owner supplies both original typed reads");
    let source = types.member().expect("the original roles bind");
    let prepared = prepare(&source, &bounds, &storage).expect("FSL seals the prepared member");
    let material =
        KaniMaterial::admit(&prepared).expect("physical material binds the original sites");
    assert!(std::ptr::eq(material.source(), &source));
    let program = material.program();
    let [entry, goal] = program.read_site_ids() else {
        panic!("one input and one condition");
    };
    let input = program.site(*entry).unwrap().read();
    let binding = input.binding().expect("an owner-issued input binding");
    assert_eq!(binding.position(), 0);
    assert!(std::ptr::eq(input.occurrence().original(), declaration));
    let plan = material.plan();
    let manifest = plan.manifest().collect::<Vec<_>>();
    assert_eq!(manifest[0].0.site(), *entry);
    assert_eq!(manifest[0].1.draw, Some(0..1));
    assert_eq!(manifest[1].0.site(), *goal);
    assert_eq!(manifest[1].1.draw, None);
    let mut rust = String::new();
    plan.write_draws(&mut rust).expect("the indexed draw emits");
    assert!(rust.contains("let cg_draw_0: bool = kani::any();"));
    assert_eq!(rust.matches("kani::any()").count(), 1);

    let candidate = [Word::Boolean(false)];
    let playback = plan
        .validate_playback(&candidate)
        .expect("the matching playback is valid");
    assert_eq!(
        plan.reify_draw(program, *entry, playback).unwrap(),
        Value::Boolean(false)
    );
    let mut observed = [Word::Boolean(true)];
    plan.observe(program, *entry, &Value::Boolean(false), &mut observed)
        .unwrap();
    assert_eq!(observed, candidate);
    assert!(matches!(
        plan.validate_playback(&[Word::I64(0)]),
        Err(MaterialError::SiteLayout { site, cause: LayoutError::Primitive { position: 0 } })
        if site == *entry
    ));
    assert!(plan.reify_draw(program, *goal, playback).is_err());
    let foreign = prepare(&source, &bounds, &storage).unwrap();
    assert!(matches!(
        plan.reify_draw(foreign.program(), *entry, playback),
        Err(MaterialError::Proof(ProofRefusal::Admission(diagnostic)))
        if diagnostic.code() == DiagnosticCode::ForeignOwner
    ));
}
