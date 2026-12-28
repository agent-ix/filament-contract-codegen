// SPDX-License-Identifier: AGPL-3.0-or-later

use filament_contract_model::SelectedExactIdentities;
use filament_exact::{
    Bounds, Cancel, CancelCause, PhysicalStop, Stop, StorageBudget, StorageClass, ValueLimits,
};
use fsl_proof_ir::{
    inventory::ProofTool,
    shape::{Extent, Order, ScalarLaw, Shape, Size},
    term::{Bounds as ProofBounds, Encoding, PhysicalPlan, RepresentationValidity},
};
use ix_trace_rs::trace;

use super::super::{
    inductive::{InductiveBackend, InductiveMaterial},
    prepare, Invocation, KaniMaterial, MaterialError, MemberOrigin, ProofRefusal, RuleKind,
    SourceReadTypes, SourceSelection,
};
use super::{compiled_function, original_function, NativeDeclarations};

#[test]
#[trace("FR-060-AC-1", "FR-060-AC-4", "FR-060-AC-5")]
fn checked_inductive_material_retains_mathematical_sizes_and_slots() {
    let cancel = Cancel::default();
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
        cancel.clone(),
    );
    let storage = StorageBudget::new(StorageClass::Workspace, 1 << 24);
    let package = compiled_function(
        concat!(
            "language \"ix:native\" edition \"1-draft\";\n",
            "profile v = \"filament.value.complete/v1\";\n",
            "function keep using v(xs: Sequence<Sequence<Integer>>): Boolean pure { true }\n",
        ),
        &bounds,
        &storage,
    );
    let original = original_function(&package, "keep");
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
    .expect("the checked function owns the mathematical domain");
    let source = types.member().unwrap();
    let prepared = prepare(&source, &bounds, &storage).unwrap();
    let program = prepared.program();
    let [entry, _] = program.read_site_ids() else {
        panic!("the prepared function has one parameter and one result read");
    };
    assert!(matches!(
        KaniMaterial::admit(&prepared),
        Err(MaterialError::RequiresBound(site)) if site == *entry
    ));
    let before = storage.live();

    for (backend, tool) in [
        (InductiveBackend::Verus, ProofTool::Verus),
        (InductiveBackend::Lean, ProofTool::Lean),
    ] {
        let material = InductiveMaterial::admit(&prepared, backend).unwrap();
        assert!(std::ptr::eq(material.source(), &source));
        assert!(std::ptr::eq(material.program(), program));
        let plan = material.plan();
        assert_eq!(plan.backend(), tool);
        assert!(plan.invocation().is_none());
        assert!(plan.unwind().is_empty());
        assert!(std::ptr::eq(plan.lemmas(), program.dependencies()));
        assert_eq!(plan.encodings().len(), program.laws().len());
        assert!(plan
            .encodings()
            .iter()
            .all(|law| matches!(law, Encoding::Exact)));
        assert!(plan
            .layout()
            .iter()
            .map(|layout| layout.site())
            .eq(program.read_site_ids().iter().copied()));
        for layout in plan.layout() {
            let [slot] = layout.slots() else {
                panic!("each original site has one Exact value slot");
            };
            assert_eq!(program.slot_shape(*slot), Some(layout.shape()));
            assert!(matches!(
                layout.validity(),
                RepresentationValidity::ExactDomain
            ));
        }

        let shape = plan.layout()[0].shape();
        assert_eq!(program.site(*entry).unwrap().shape(), shape);
        let Some(Shape::Seq {
            elem: inner,
            size: Size::Mathematical,
            order: Order::Sequence,
        }) = program.shape(shape)
        else {
            panic!("the outer sequence keeps its original mathematical size");
        };
        let Some(Shape::Seq {
            elem: integer,
            size: Size::Mathematical,
            order: Order::Sequence,
        }) = program.shape(*inner)
        else {
            panic!("the nested sequence keeps its original mathematical size");
        };
        assert!(matches!(
            program.shape(*integer),
            Some(Shape::Scalar(ScalarLaw::Integral(Extent::Mathematical)))
        ));
        assert!(storage.live() > before);
    }

    assert_eq!(storage.live(), before);
    let full = storage.reserve(storage.bound() - before).unwrap();
    assert!(matches!(
        InductiveMaterial::admit(&prepared, InductiveBackend::Verus),
        Err(MaterialError::Proof(ProofRefusal::Stopped(Stop::Physical(
            PhysicalStop::WorkspaceLimit { .. }
        ))))
    ));
    cancel.cancel(CancelCause::Requested);
    assert!(matches!(
        InductiveMaterial::admit(&prepared, InductiveBackend::Lean),
        Err(MaterialError::Proof(ProofRefusal::Stopped(
            Stop::Cancelled {
                cause: CancelCause::Requested,
            }
        )))
    ));
    drop(full);
    assert_eq!(storage.live(), before);
}
