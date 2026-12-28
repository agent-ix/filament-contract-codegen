// SPDX-License-Identifier: AGPL-3.0-or-later

use filament_contract_model::{
    CheckedOccurrenceRole, CheckedPackageReadLimits, CheckedPackageV2, CheckedPackageV2ReadResult,
    SelectedExactIdentities,
};
use filament_exact::{Cancel, CancelCause, CardinalityBound, StorageClass, ValueLimits};
use fsl_foundation::exec::{Exec, StorageOwner};
use fsl_package_read::source_read::{EvaluationWitnessSupplier, SourceWitnessSupplier};
use fsl_proof_ir::shape::Size;
use ix_trace_rs::trace;

use super::scalar_inputs::NativeDeclarations;
use super::*;
use crate::core::fsl_replay::{
    compile_admitted, CompileRequest, CompileUnit, DependencyInput, ReplayLimits, StageLimits,
};

#[path = "collection_matrix_tests.rs"]
mod collection_matrix_tests;
#[path = "native_tests.rs"]
pub(super) mod native_tests;
#[path = "scalar_matrix_tests.rs"]
mod scalar_matrix_tests;

fn compiled_function(
    source: &str,
    bounds: &Bounds,
    storage: &StorageBudget,
) -> (Box<CheckedPackageV2>, SelectedExactIdentities) {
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
    let package = match CheckedPackageV2::read(
        emitted.package().bytes(),
        CheckedPackageReadLimits::bounded(),
        emitted.evidence(),
    ) {
        CheckedPackageV2ReadResult::Admitted(package) => package,
        refused => panic!("the original checked package is admitted: {refused:?}"),
    };
    let identities = SourceWitnessSupplier::new(emitted.shared_emission())
        .supply(&package, bounds, storage)
        .expect("the source emission supplies the admitted package's full type witness")
        .identities
        .expect("the source supply retains its selected identities");
    (package, identities)
}

fn original_function<'a>(package: &'a CheckedPackageV2, name: &str) -> Occurrence<'a> {
    let declaration = package
        .resolved_graph()
        .nodes
        .iter()
        .find(|node| {
            node.declaration.as_ref().is_some_and(|decl| {
                matches!(decl.qualified_name.as_slice(), [component] if component.as_ref() == name)
            })
        })
        .expect("original declaration");
    let occurrence = declaration
        .occurrences
        .iter()
        .find(|occurrence| occurrence.role == CheckedOccurrenceRole::Declaration)
        .expect("original declaration occurrence");
    Occurrence::from_checked(package, &declaration.node_id, occurrence).unwrap()
}

#[trace("FR-060-AC-1", "FR-060-AC-5", "FR-025-AC-24")]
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
    let (package, identities) = compiled_function(source, &bounds, &storage);
    let original = original_function(&package, "choose");
    let declaration = original.original();
    let draws = function_scalar_inputs(original, &bounds, &storage).unwrap();
    assert_eq!(draws.slots().lanes().len(), 1);
    assert_eq!(draws.slots().lanes()[0].domain, Domain::Boolean);
    let scope = ProofBounds::admit(Box::new([]), Box::new([]), 0, None).unwrap();
    let invocation = Invocation::<(), ()>::InputsOnly;
    let declarations = NativeDeclarations(identities);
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
    let live = storage.live();
    let filled = storage.reserve(storage.bound() - live).unwrap();
    let program = prepared.program();
    let first_bytes = program.indexed_sites().len()
        * (size_of::<Representation>() + size_of::<SiteLayout>() + size_of::<Slot>());
    let first_bytes = first_bytes + program.laws().len() * size_of::<Encoding<'_, ()>>();
    assert!(matches!(
        KaniMaterial::admit(&prepared),
        Err(MaterialError::Proof(ProofRefusal::Stopped(Stop::Physical(
            PhysicalStop::WorkspaceLimit { class: StorageClass::Workspace, bound, requested: Needed::Exact(requested) }
        )))) if bound == storage.bound() && requested == bound + first_bytes as u64
    ));
    drop(filled);
    assert_eq!(storage.live(), live);
    let material =
        KaniMaterial::admit(&prepared).expect("physical material binds the original sites");
    assert!(std::ptr::eq(material.source(), &source));
    let program = material.program();
    let [entry] = program.read_site_ids() else {
        panic!("one original input");
    };
    let input = program.site(*entry).unwrap().read();
    let binding = input.binding().expect("an owner-issued input binding");
    assert_eq!(binding.position(), 0);
    assert!(std::ptr::eq(input.occurrence().original(), declaration));
    let plan = material.plan();
    let manifest = plan.manifest().collect::<Vec<_>>();
    assert_eq!(manifest[0].0.site(), *entry);
    assert_eq!(manifest[0].1.draw, Some(0..1));
    let instructions = plan.site_instructions().collect::<Vec<_>>();
    let assertion = instructions
        .iter()
        .find(|instruction| matches!(instruction.operation(), Op::Assert(_)))
        .expect("the original condition is asserted");
    let goal = assertion.id();
    let (_, goal_layout) = manifest
        .iter()
        .find(|(representation, _)| representation.site() == goal)
        .expect("the defined condition has a physical layout");
    assert_eq!(goal_layout.draw, None);
    assert!(assertion.outputs().is_empty());
    for (representation, _) in manifest {
        let [slot] = representation.slots() else {
            panic!("one exact-domain representation");
        };
        assert_eq!(slot.site(), Some(representation.site()));
        assert!(instructions.iter().any(|instruction| {
            instruction
                .outputs()
                .contains(&(*slot, representation.shape()))
        }));
    }
    let assertion_input = assertion.inputs();
    assert!(instructions.iter().any(|instruction| {
        matches!(instruction.outputs(), [(slot, _)] if assertion_input == [*slot])
    }));
    assert!(instructions.iter().any(|instruction| {
        matches!(instruction.operation(), Op::Return)
            && !instruction.inputs().is_empty()
            && instruction.outputs().is_empty()
    }));
    let mut rust = String::new();
    plan.write_draws(&mut rust).expect("the indexed draw emits");
    assert!(rust.contains("let cg_draw_0: bool = kani::any();"));
    assert_eq!(rust.matches("kani::any()").count(), 1);

    let candidate = [Word::Boolean(false)];
    let playback = plan
        .validate_playback(&candidate)
        .expect("the matching playback is valid");
    assert!(plan
        .population_draw(program, *entry, playback)
        .unwrap()
        .is_none());
    assert!(matches!(
        plan.reify_draw(program, *entry, playback).unwrap(),
        Value::Boolean(false)
    ));
    let mut observed = [Word::Boolean(true)];
    plan.observe(program, *entry, &Value::Boolean(false), &mut observed)
        .unwrap();
    assert_eq!(observed, candidate);
    assert!(matches!(
        plan.validate_playback(&[Word::I64(0)]),
        Err(MaterialError::SiteLayout { site, cause: LayoutError::Primitive { position: 0 } })
        if site == *entry
    ));
    assert!(plan.reify_draw(program, goal, playback).is_err());
    let foreign = prepare(&source, &bounds, &storage).unwrap();
    assert!(matches!(
        plan.reify_draw(foreign.program(), *entry, playback),
        Err(MaterialError::Proof(ProofRefusal::Admission(diagnostic)))
        if diagnostic.code() == DiagnosticCode::ForeignOwner
    ));
    bounds.cancel().cancel(CancelCause::Requested);
    let mut unchanged = [Word::Boolean(true)];
    assert!(matches!(
        plan.observe(program, *entry, &Value::Boolean(false), &mut unchanged),
        Err(MaterialError::Transport(TransportError::Stopped(
            Stop::Cancelled {
                cause: CancelCause::Requested
            }
        )))
    ));
    assert_eq!(unchanged, [Word::Boolean(true)]);
}

#[trace("FR-060-AC-5")]
#[test]
fn cancelled_material_refuses_to_emit_even_without_draws() {
    let bounds = Bounds::new(native_tests::limits(64), Cancel::default());
    let storage = StorageBudget::new(StorageClass::Workspace, 1 << 24);
    native_tests::with_native_reads("", &bounds, &storage, |_, plan| {
        assert_eq!(plan.draw_count(), 0);
        assert!(plan.draws().next().is_none());
        let mut artifact = String::from("retained");
        plan.write_draws(&mut artifact).unwrap();
        bounds.cancel().cancel(CancelCause::Requested);
        assert!(matches!(
            plan.write_draws(&mut artifact),
            Err(MaterialError::Proof(ProofRefusal::Stopped(
                Stop::Cancelled {
                    cause: CancelCause::Requested
                }
            )))
        ));
        assert_eq!(artifact, "retained");
    });
}

#[trace("FR-060-AC-1")]
#[test]
fn quantified_collection_keeps_its_checked_unwind_and_site_free_element() {
    let bounds = Bounds::new(native_tests::limits(64), Cancel::default());
    let storage = StorageBudget::new(StorageClass::Workspace, 1 << 24);
    let (package, identities) = compiled_function(
        r#"language "ix:native" edition "1-draft";
profile v = "filament.value.complete/v1";
function allFlags using v(flags: Sequence<Boolean>[0, 3]): Boolean pure {
    forall(flag in flags: flag)
}
"#,
        &bounds,
        &storage,
    );
    let original = original_function(&package, "allFlags");
    let scope = ProofBounds::admit(Box::new([]), Box::new([]), 0, None).unwrap();
    let invocation = Invocation::<(), ()>::InputsOnly;
    let declarations = NativeDeclarations(identities);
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
    .unwrap();
    let source = types.member().unwrap();
    let prepared = prepare(&source, &bounds, &storage).unwrap();
    let material = KaniMaterial::admit(&prepared).unwrap();
    let program = material.program();
    let plan = material.plan();
    let iteration = program
        .blocks()
        .iter()
        .flat_map(|block| block.body())
        .find(|instruction| matches!(instruction.operation(), Op::Iterate(..)))
        .expect("the authored quantifier lowers to iteration");
    let Op::Iterate(bound, _) = iteration.operation() else {
        unreachable!()
    };
    assert_eq!(plan.unwind(), &[*bound]);
    assert_eq!(
        program.bound(bound.ordinal()),
        Some((*bound, Size::Finite(CardinalityBound::at_most(3))))
    );
    let [(child, captures)] = iteration.children() else {
        panic!("one child region binds the collection element");
    };
    let parameters = program.blocks()[child.ordinal() as usize].params();
    assert_eq!(parameters.len(), captures.len() + 1);
    let (element, _) = parameters[captures.len()];
    assert!(element.site().is_none());
    let body_return = plan
        .site_instructions()
        .find(|instruction| {
            instruction.block() == *child && matches!(instruction.operation(), Op::Return)
        })
        .expect("the original body returns its bound element");
    assert_eq!(body_return.inputs(), &[element]);
    assert!(body_return.outputs().is_empty());
    assert!(plan
        .manifest()
        .all(|(representation, _)| !representation.slots().contains(&element)));
}
