//! Component and native frame-dispatch controls.

use std::cell::Cell;

use super::*;
use filament_exact::{
    Bounds, Cancel, Identifier, NodeKey, PathSegment, StorageBudget, StorageClass,
};
use fsl_foundation::{
    exec::{Exec, StorageOwner},
    Setting,
};
use fsl_replay::{
    CallSiteInputs, CallSiteUnit, DeclarationKey, DependencyInput, DocumentRef, OperationName,
    RequestClocks, SelectedObject, SourceIdentity,
};
use fsl_replay_base::{
    identity::ProfileSelection,
    request::{ReplayPackage, StateEnvironment},
    target::RequestTargetWire,
    witness::{CanonicalAssignment, ClaimedChange, WitnessValue},
};
use fsl_semantics::model::key::PopulationKey;
use ix_trace_rs::trace;
use serde_json::json;

thread_local! {
    static FINAL_CANCEL: Cell<Option<CancelCause>> = const { Cell::new(None) };
    static DISPATCHES: Cell<usize> = const { Cell::new(0) };
}

pub(super) fn before_final_poll(cancel: &Cancel) {
    if let Some(cause) = FINAL_CANCEL.take() {
        assert_eq!(cancel.cause(), None);
        cancel.cancel(cause);
    }
}

pub(super) fn record_dispatch() {
    DISPATCHES.set(DISPATCHES.get() + 1);
}

fn observed_read(
    request: ReplayRequestWire,
    packet: WitnessPacket<FrameCounterexample>,
    caller: &CallerLimits,
    cancel: &Cancel,
    at_final_poll: Option<CancelCause>,
) -> (Result<FrameReplayResult, RetainedFrameReplayError>, usize) {
    FINAL_CANCEL.set(at_final_poll);
    DISPATCHES.set(0);
    let result = replay_retained_frame(request, packet, caller, cancel);
    FINAL_CANCEL.take();
    (result, DISPATCHES.take())
}

fn node(name: &str) -> NodeKey {
    let (bounds, storage) = owners();
    NodeKey::construct(
        "retained-component".to_owned(),
        vec![PathSegment::Text(name.to_owned())],
        0,
        &bounds,
        &storage,
    )
    .unwrap()
}

fn identifier(name: &str) -> Identifier {
    let (bounds, storage) = owners();
    Identifier::construct(name.to_owned(), &bounds, &storage).unwrap()
}

fn owners() -> (Bounds, StorageBudget) {
    (
        Bounds::new(
            fsl_foundation::setting::default_value_limits(),
            Cancel::new(),
        ),
        StorageBudget::new(StorageClass::Workspace, 1 << 24),
    )
}

fn exec<'a>(bounds: &'a Bounds, storage: &StorageBudget) -> Exec<'a> {
    Exec::route_root(
        bounds,
        StorageOwner::new(storage.clone(), "codegen.retained_frame"),
    )
}

fn input_assignments() -> Vec<CanonicalAssignment> {
    vec![
        CanonicalAssignment {
            parameter: node("z"),
            value: WitnessValue::Integer(7),
        },
        CanonicalAssignment {
            parameter: node("a"),
            value: WitnessValue::Boolean(false),
        },
    ]
}

fn request() -> ReplayRequestWire {
    ReplayRequestWire {
        // Only metadata helpers are under test, not package admission.
        package: ReplayPackage::read(b"{}", 2).unwrap(),
        profile_selections: vec![
            ProfileSelection::new("profile-z".to_owned(), "second".to_owned()),
            ProfileSelection::new("profile-a".to_owned(), "first".to_owned()),
        ],
        dependencies: Vec::new(),
        replay_target: RequestTargetWire::default(),
        source: std::sync::Arc::new(ReplaySource::Input(input_assignments())),
        invocation: None,
        observation: None,
        source_invocation: None,
        certificate: None,
        obligation_identity: fsl_package::ObligationIdentity::new(node("frame"), None, 0),
        backend: "kani".to_owned(),
        state_environment: StateEnvironment::default(),
        value_limits: CallerLimits::default().value,
        stage_limits: Default::default(),
        supplied_limits: None,
        object_environment: None,
        declared_domains: Vec::new(),
        byte_provision: Vec::new(),
        documents: Vec::new(),
    }
}

fn metadata_packet(request: &ReplayRequestWire) -> WitnessPacket<FrameCounterexample> {
    let ReplaySource::Input(assignments) = request.source.as_ref() else {
        unreachable!()
    };
    let (bounds, storage) = owners();
    WitnessPacket {
        profile_selections: Some(request.profile_selections.clone()),
        run_limits: Some(request.value_limits),
        declared_domains: Some(
            request
                .declared_domains
                .iter()
                .map(|d| d.checked_copy(&bounds, &storage).unwrap())
                .collect(),
        ),
        backend: Some(request.backend.clone()),
        source: Some(EnvelopeSource::Input(
            assignments
                .iter()
                .map(|a| a.checked_copy(&bounds, &storage).unwrap())
                .collect(),
        )),
        ..Default::default()
    }
}

#[trace("FR-024-AC-81")]
#[test]
fn ordered_domain_rows_backend_and_witness_bytes_are_not_normalized() {
    use filament_exact::Integer;
    use filament_semantic_value::bound::DomainKey;
    use fsl_foundation::bound::{DomainKind, FiniteBound, ProofBound};
    use fsl_replay_base::{identity::DeclaredDomain, witness::Witness};

    let mut request = request();
    let (bounds, storage) = owners();
    let domain = |name: &str, upper: i64| {
        DeclaredDomain::new(
            ProofBound::new(
                DomainKey::Node {
                    node: node(name),
                    path: vec![1],
                },
                Some(DomainKind::Integer),
                FiniteBound::integer_range(
                    Integer::from(0_i64),
                    Integer::from(upper),
                    &bounds,
                    &storage,
                )
                .unwrap(),
            )
            .unwrap(),
        )
    };
    request.declared_domains = vec![domain("z", 7), domain("a", 9)];
    let control = metadata_packet(&request);
    compare_metadata(&request, &control, &Cancel::new()).unwrap();
    let mut reversed = metadata_packet(&request);
    reversed.declared_domains.as_mut().unwrap().reverse();
    assert!(matches!(
        compare_metadata(&request, &reversed, &Cancel::new()),
        Err(RetainedFrameReplayError::Collision(
            RetainedFrameMember::Domains
        ))
    ));
    let mut changed = metadata_packet(&request);
    changed.declared_domains.as_mut().unwrap()[0] = domain("z", 8);
    assert!(matches!(
        compare_metadata(&request, &changed, &Cancel::new()),
        Err(RetainedFrameReplayError::Collision(
            RetainedFrameMember::Domains
        ))
    ));
    changed = control;
    changed.backend = Some("another-backend".to_owned());
    assert!(matches!(
        compare_metadata(&request, &changed, &Cancel::new()),
        Err(RetainedFrameReplayError::Collision(
            RetainedFrameMember::Backend
        ))
    ));
    let witness =
        Witness::parse("<<<assertion|module::harness|check|value=7>>>".to_owned()).unwrap();
    request.source = std::sync::Arc::new(ReplaySource::Witness(witness.clone()));
    let mut packet = metadata_packet_for_witness(&request, witness);
    compare_metadata(&request, &packet, &Cancel::new()).unwrap();
    packet.source = Some(EnvelopeSource::Witness(
        Witness::parse("<<<assertion|module::harness|check|value=8>>>".to_owned()).unwrap(),
    ));
    assert!(matches!(
        compare_metadata(&request, &packet, &Cancel::new()),
        Err(RetainedFrameReplayError::Collision(
            RetainedFrameMember::Source
        ))
    ));
    packet.source = Some(EnvelopeSource::ModelTrace);
    assert!(matches!(
        compare_metadata(&request, &packet, &Cancel::new()),
        Err(RetainedFrameReplayError::Collision(
            RetainedFrameMember::Source
        ))
    ));
}

fn metadata_packet_for_witness(
    request: &ReplayRequestWire,
    witness: fsl_replay_base::witness::Witness,
) -> WitnessPacket<FrameCounterexample> {
    WitnessPacket {
        profile_selections: Some(request.profile_selections.clone()),
        run_limits: Some(request.value_limits),
        declared_domains: Some(
            request
                .declared_domains
                .iter()
                .map(|d| {
                    let (bounds, storage) = owners();
                    d.checked_copy(&bounds, &storage).unwrap()
                })
                .collect(),
        ),
        backend: Some(request.backend.clone()),
        source: Some(EnvelopeSource::Witness(witness)),
        ..Default::default()
    }
}

#[trace("FR-024-AC-81")]
#[test]
fn retained_metadata_keeps_order_and_each_input_assignment_value() {
    let request = request();
    let control = metadata_packet(&request);
    compare_metadata(&request, &control, &Cancel::new()).unwrap();
    let mut reversed = metadata_packet(&request);
    reversed.profile_selections.as_mut().unwrap().reverse();
    assert!(matches!(
        compare_metadata(&request, &reversed, &Cancel::new()),
        Err(RetainedFrameReplayError::Collision(
            RetainedFrameMember::Profiles
        ))
    ));
    let mut changed = metadata_packet(&request);
    changed.profile_selections.as_mut().unwrap()[0] =
        ProfileSelection::new("profile-z".to_owned(), "changed".to_owned());
    assert!(matches!(
        compare_metadata(&request, &changed, &Cancel::new()),
        Err(RetainedFrameReplayError::Collision(
            RetainedFrameMember::Profiles
        ))
    ));
    let mut reversed = metadata_packet(&request);
    let Some(EnvelopeSource::Input(rows)) = &mut reversed.source else {
        unreachable!()
    };
    rows.reverse();
    assert!(matches!(
        compare_metadata(&request, &reversed, &Cancel::new()),
        Err(RetainedFrameReplayError::Collision(
            RetainedFrameMember::Source
        ))
    ));
    for index in 0..2 {
        let mut changed = metadata_packet(&request);
        let Some(EnvelopeSource::Input(rows)) = &mut changed.source else {
            unreachable!()
        };
        rows[index].value = WitnessValue::Integer(99);
        assert!(matches!(
            compare_metadata(&request, &changed, &Cancel::new()),
            Err(RetainedFrameReplayError::Collision(
                RetainedFrameMember::Source
            ))
        ));
    }
}

#[trace("FR-024-AC-81", "FR-024-AC-83")]
#[test]
fn raw_value_limit_collision_is_reported_before_dispatch() {
    let mut request = request();
    request.value_limits.value_occurrences = 4;
    let mut packet = metadata_packet(&request);
    packet.run_limits.as_mut().unwrap().value_occurrences = 5;
    assert!(matches!(
        compare_metadata(&request, &packet, &Cancel::new()),
        Err(RetainedFrameReplayError::Collision(
            RetainedFrameMember::ValueLimits
        ))
    ));
    assert_eq!(request.value_limits.value_occurrences, 4);
    assert_eq!(packet.run_limits.unwrap().value_occurrences, 5);
}

#[trace("FR-024-AC-83")]
#[test]
fn equal_value_limits_cannot_exceed_the_callers_named_grant() {
    let mut request = request();
    let mut caller = CallerLimits::default();
    caller.value.value_occurrences = 4;
    request.value_limits.value_occurrences = 5;
    let packet = metadata_packet(&request);
    compare_metadata(&request, &packet, &Cancel::new()).unwrap();
    assert!(matches!(
        admit_budgets(&request, &caller, &Cancel::new()),
        Err(RetainedFrameReplayError::Budget {
            setting,
            requested: 5,
            granted: 4,
        }) if setting == "value_occurrences"
    ));
    caller.value.value_occurrences = 5;
    admit_budgets(&request, &caller, &Cancel::new()).unwrap();
    assert_eq!(request.value_limits.value_occurrences, 5);
}

#[test]
#[trace("FR-024-AC-81", "FR-024-AC-83", "TC-035")]
fn retained_frame_observation_grant_precedes_native_dispatch() {
    let mut caller = CallerLimits::default();
    let setting = Setting::ObservationInputBytes;
    let default = setting.default_bound().unwrap();
    caller.observation.document_bytes = 0;

    for explicit in [false, true] {
        let (mut wire, packet) = native_pair();
        if explicit {
            wire.stage_limits.insert(setting.name().to_owned(), default);
        }
        let (result, dispatches) = observed_read(wire, packet, &caller, &Cancel::new(), None);
        assert!(
            matches!(result, Err(RetainedFrameReplayError::Budget { setting: name, requested, granted: 0 })
            if name == setting.name() && requested == default)
        );
        assert_eq!(dispatches, 0);
    }

    let (collision_request, mut collision) = native_pair();
    collision.run_limits.as_mut().unwrap().value_occurrences -= 1;
    let (result, dispatches) =
        observed_read(collision_request, collision, &caller, &Cancel::new(), None);
    assert!(matches!(
        result,
        Err(RetainedFrameReplayError::Collision(
            RetainedFrameMember::ValueLimits
        ))
    ));
    assert_eq!(dispatches, 0);

    caller.observation.document_bytes = default;
    caller.format.output_bytes = 0;
    let (request, packet) = native_pair();
    let (result, dispatches) = observed_read(request, packet, &caller, &Cancel::new(), None);
    result.expect("the native frame settles at the exact observation grant");
    assert_eq!(dispatches, 1);
}

#[test]
#[trace("FR-024-AC-83", "TC-035")]
fn retained_frame_final_poll_stops_the_original_cancel_before_dispatch() {
    let caller = CallerLimits::default();
    for cause in [CancelCause::Requested, CancelCause::Deadline] {
        let (request, packet) = native_pair();
        let cancel = Cancel::new();
        let (result, dispatches) = observed_read(request, packet, &caller, &cancel, Some(cause));
        assert_eq!(cancel.cause(), Some(cause));
        assert!(
            matches!(result, Err(RetainedFrameReplayError::Cancelled(found)) if found == cause)
        );
        assert_eq!(dispatches, 0);
    }

    let (request, packet) = native_pair();
    let (result, dispatches) = observed_read(request, packet, &caller, &Cancel::new(), None);
    result.expect("the same uncancelled frame settles through the native executor");
    assert_eq!(dispatches, 1);
}

// Compile a small native operation and let FSL supply all selected identities. The before/after
// observations describe the same object; the creation claim therefore does not reproduce.
fn native_pair() -> (ReplayRequestWire, WitnessPacket<FrameCounterexample>) {
    const MODEL: &str = "test/frame-boundary";
    const OBJECT: &str = "ix://test/frame-boundary/Cell";
    const POPULATION: &str = "ix://test/frame-boundary/cells";
    const SOURCE: &[u8] = b"language \"ix:native\" edition \"1-draft\";\n\
        profile v = \"filament.model.complete/v1\";\n\
        model M = \"test/frame-boundary\";\n\
        pre Guard using v on M::Cell::step { true }\n";

    let bytes = |value: serde_json::Value| value.to_string().into_bytes();
    let provenance = json!({"source": {"sourceIdentity": "ix://test/frame-boundary/spec",
        "path": "model.fspec", "startLine": 1, "startColumn": 1}});
    let construct = |name, meaning| {
        json!({"kind": {"module": MODEL, "name": name},
        "moduleVersion": "1.0.0", "construct": {"identity": "none", "shape": "record",
        "members": {}, "meaning": meaning}})
    };
    let model = bytes(json!({
        "contractVersion": "2.0.0", "canonicalization": {"algorithm": "rfc8785-v1"},
        "source": {"identity": "ix://test/frame-boundary/spec", "version": "1.0.0", "dialect": "spec-bundle"},
        "package": {"identity": MODEL, "version": "1.0.0", "mappingVersions": [], "profileVersions": []},
        "occurrences": [], "extensions": [],
        "constructs": [
            construct("object_type", "filament.meaning.model.object-type/v1"),
            construct("population", "filament.meaning.model.population/v1")
        ],
        "types": [{"identity": OBJECT, "displayName": "Cell",
            "kind": {"module": MODEL, "name": "object_type"}, "roles": [], "origin": provenance,
            "constraints": [], "extensions": [], "unknownPolicy": "reject", "supertypes": [],
            "fields": [], "operations": [{"identity": "ix://test/frame-boundary/Cell/step",
                "name": "step", "params": [], "pre": [], "post": [], "origin": provenance,
                "frame": {"modifies": [], "creates": [], "deletes": [OBJECT]}}]}],
        "populations": [{"identity": POPULATION, "displayName": "cells",
            "kind": {"module": MODEL, "name": "population"}, "members": [OBJECT],
            "extent": "closed", "origin": provenance}]
    }));
    let (bounds, storage) = owners();
    let packages = fsl_model_intake::package_input([model.as_slice()], &bounds, &storage).unwrap();
    let operation = OperationName {
        model: identifier("M"),
        object: identifier("Cell"),
        operation: identifier("step"),
    };
    let located = crate::call_site_context()
        .call_site::<fsl_package::UseEmissionBudget, _>(
            SourceIdentity::new("test", "frame-source"),
            CallSiteUnit::new("frame-boundary", "frame-source", SOURCE),
            CallSiteInputs {
                packages: &packages,
                dependencies: &DependencyInput::default(),
                clocks: &RequestClocks::default(),
            },
            &operation,
            &exec(&bounds, &storage),
        )
        .unwrap();
    let label = |identity| json!({"authority": "test", "identity": identity});
    let snapshot = |observation| {
        bytes(json!({"format": "filament.state.snapshot/v1",
        "identity": label(observation), "observation": observation, "model": {"identity": MODEL},
        "populations": [{"population": POPULATION, "complete": true,
            "objects": [{"key": "cell", "type": OBJECT, "fields": {}}]}]}))
    };
    let invocation = bytes(
        json!({"format": "filament.state.invocation/v1", "identity": label("call"),
        "model": {"identity": MODEL}, "context": OBJECT, "operation": "step",
        "self": {"population": POPULATION, "key": "cell"}, "pre": {"identity": label("pre")},
        "post": {"identity": label("post")}, "parameters": {}, "result": null,
        "created": [], "deleted": []}),
    );

    let site = located.site;
    let mut request = request();
    request.package =
        ReplayPackage::read(&located.package, CallerLimits::default().replay.input_bytes).unwrap();
    request.profile_selections.clear();
    request.replay_target = RequestTargetWire::frame_operation(site.frame_operation.clone());
    request.source = std::sync::Arc::new(ReplaySource::Input(vec![]));
    request.obligation_identity = site.obligation_identity().clone();
    request.backend = "fixture".to_owned();
    request.byte_provision = vec![(
        "test".to_owned(),
        "frame-source".to_owned(),
        SOURCE.to_vec(),
    )];
    request.documents = vec![model, invocation, snapshot("pre"), snapshot("post")];
    let packet = WitnessPacket {
        obligation_identity: Some(request.obligation_identity.clone()),
        occurrence_key: Some(site.frame_occurrence.clone()),
        clause_node: Some(site.frame.clone()),
        replay_target: request.replay_target.members.clone(),
        trace_position: Some(None),
        family_payload: Some(FrameCounterexample {
            anchor: site.anchor,
            frame: site.frame,
            occurrence: site.frame_occurrence,
            invocation: DocumentRef {
                authority: "test".to_owned(),
                identity: "call".to_owned(),
            },
            change: ClaimedChange::Created {
                object: SelectedObject {
                    population: PopulationKey::decode(POPULATION.to_owned()),
                    key: "extra".to_owned(),
                },
                type_name: DeclarationKey {
                    package: MODEL.to_owned(),
                    node: OBJECT.to_owned(),
                },
            },
        }),
        ..metadata_packet(&request)
    };
    (request, packet)
}
