//! Component controls; these do not claim independent frame selection or backend evidence.

use super::*;
use filament_exact::{NodeKey, PathSegment};
use fsl_replay_base::{
    identity::ProfileSelection,
    request::{ReplayPackage, StateEnvironment},
    target::RequestTargetWire,
    witness::{CanonicalAssignment, WitnessValue},
};
use ix_trace_rs::trace;

fn node(name: &str) -> NodeKey {
    NodeKey::new(
        "retained-component",
        vec![PathSegment::Text(name.to_owned())],
        0,
    )
    .unwrap()
}

fn request() -> ReplayRequestWire {
    ReplayRequestWire {
        // Only metadata/document helpers are under test, not package admission.
        package: ReplayPackage::read(b"{}", 2).unwrap(),
        profile_selections: vec![
            ProfileSelection::new("profile-z".to_owned(), "second".to_owned()),
            ProfileSelection::new("profile-a".to_owned(), "first".to_owned()),
        ],
        dependencies: Vec::new(),
        replay_target: RequestTargetWire::default(),
        source: ReplaySource::Input(vec![
            CanonicalAssignment {
                parameter: node("z"),
                value: WitnessValue::Integer(7),
            },
            CanonicalAssignment {
                parameter: node("a"),
                value: WitnessValue::Boolean(false),
            },
        ]),
        invocation: None,
        observation: None,
        source_invocation: None,
        certificate: None,
        obligation_identity: fsl_package::ObligationIdentity::new(node("frame"), None, 0),
        backend: "kani".to_owned(),
        state_environment: StateEnvironment::default(),
        accounting_limits: CallerLimits::default().accounting.0,
        stage_limits: Default::default(),
        supplied_limits: None,
        object_environment: None,
        declared_domains: Vec::new(),
        byte_provision: Vec::new(),
        documents: Vec::new(),
    }
}

fn metadata_packet(request: &ReplayRequestWire) -> WitnessPacket<FrameCounterexample> {
    let ReplaySource::Input(assignments) = &request.source else {
        unreachable!()
    };
    WitnessPacket {
        profile_selections: Some(request.profile_selections.clone()),
        run_limits: Some(request.accounting_limits),
        declared_domains: Some(request.declared_domains.clone()),
        backend: Some(request.backend.clone()),
        source: Some(EnvelopeSource::Input(assignments.clone())),
        ..Default::default()
    }
}

#[trace("FR-024-AC-81")]
#[test]
fn retained_metadata_keeps_order_and_each_input_assignment_value() {
    let request = request();
    let control = metadata_packet(&request);
    compare_metadata(&request, &control, &Cancel::new()).unwrap();
    let mut reversed = control.clone();
    reversed.profile_selections.as_mut().unwrap().reverse();
    assert!(matches!(
        compare_metadata(&request, &reversed, &Cancel::new()),
        Err(RetainedFrameReplayError::Collision(
            RetainedFrameMember::Profiles
        ))
    ));
    let mut changed = control.clone();
    changed.profile_selections.as_mut().unwrap()[0] =
        ProfileSelection::new("profile-z".to_owned(), "changed".to_owned());
    assert!(matches!(
        compare_metadata(&request, &changed, &Cancel::new()),
        Err(RetainedFrameReplayError::Collision(
            RetainedFrameMember::Profiles
        ))
    ));
    let mut reversed = control.clone();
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
        let mut changed = control.clone();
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
fn raw_accounting_collision_precedes_a_stage_replacement_that_hides_it() {
    let mut request = request();
    request.accounting_limits.work_units = 4;
    let mut packet = metadata_packet(&request);
    packet.run_limits.as_mut().unwrap().work_units = 5;
    request
        .stage_limits
        .insert("accounting.work_units".to_owned(), 8);
    assert_eq!(request.effective_accounting_limits().work_units, 8);
    assert!(matches!(
        compare_metadata(&request, &packet, &Cancel::new()),
        Err(RetainedFrameReplayError::Collision(
            RetainedFrameMember::Accounting
        ))
    ));
    assert_eq!(request.accounting_limits.work_units, 4);
    assert_eq!(packet.run_limits.unwrap().work_units, 5);
}

#[trace("FR-024-AC-83")]
#[test]
fn equal_raw_budgets_cannot_launder_an_above_grant_replacement() {
    let mut request = request();
    let mut caller = CallerLimits::default();
    caller.accounting.0.work_units = 4;
    request.accounting_limits = caller.accounting.0;
    request
        .stage_limits
        .insert("accounting.work_units".to_owned(), 5);
    let packet = metadata_packet(&request);
    compare_metadata(&request, &packet, &Cancel::new()).unwrap();
    assert!(matches!(
        admit_budgets(&request, &caller, &Cancel::new()),
        Err(RetainedFrameReplayError::Budget {
            requested: 5,
            granted: 4,
            ..
        })
    ));
    request
        .stage_limits
        .insert("accounting.work_units".to_owned(), 4);
    admit_budgets(&request, &caller, &Cancel::new()).unwrap();
    assert_eq!(request.accounting_limits.work_units, 4);
}

fn document(value: serde_json::Value) -> Vec<u8> {
    serde_json::to_vec(&value).unwrap()
}

#[trace("FR-024-AC-82")]
#[test]
fn native_neutral_intake_is_lazy_and_refuses_both_duplicate_identity_domains() {
    let mut request = request();
    let unselected = document(serde_json::json!({
        "package": {"identity": "unselected/model"}, "types": "not a valid selected model"
    }));
    request.documents.push(unselected.clone());
    let models = admit_documents(&request, &CallerLimits::default(), &Cancel::new()).unwrap();
    assert_eq!(
        models.get("unselected/model").unwrap().tree()["types"],
        "not a valid selected model"
    );
    request.documents.push(unselected.clone());
    assert!(
        matches!(admit_documents(&request, &CallerLimits::default(), &Cancel::new()),
        Err(RetainedFrameReplayError::DuplicatePackage(identity)) if identity == "unselected/model")
    );
    request.documents.truncate(1);
    request.byte_provision = vec![
        (
            "source".to_owned(),
            "same".to_owned(),
            b"original source".to_vec(),
        ),
        (
            "source".to_owned(),
            "same".to_owned(),
            b"original source".to_vec(),
        ),
    ];
    assert!(matches!(
        admit_documents(&request, &CallerLimits::default(), &Cancel::new()),
        Err(RetainedFrameReplayError::DuplicateProvision { .. })
    ));
}

#[trace("FR-024-AC-82", "FR-024-AC-83")]
#[test]
fn original_state_channels_keep_labels_and_exact_byte_bound() {
    let mut request = request();
    let state = document(serde_json::json!({
        "format": "filament.state.snapshot/v1",
        "identity": {"authority": "example", "identity": "pre"}, "populations": []
    }));
    request.documents = vec![state.clone()];
    request.byte_provision = vec![("example".to_owned(), "pre".to_owned(), state.clone())];
    let mut caller = CallerLimits::default();
    caller.replay.input_bytes = state.len() as u64;
    admit_documents(&request, &caller, &Cancel::new()).unwrap();
    caller.replay.input_bytes -= 1;
    assert!(matches!(
        admit_documents(&request, &caller, &Cancel::new()),
        Err(RetainedFrameReplayError::Budget { .. })
    ));
    caller.replay.input_bytes += 1;
    request.byte_provision[0].1 = "other".to_owned();
    assert!(matches!(
        admit_documents(&request, &caller, &Cancel::new()),
        Err(RetainedFrameReplayError::StateLabels { .. })
    ));
    request.byte_provision[0].1 = "pre".to_owned();
    request.documents.push(state);
    assert!(matches!(
        admit_documents(&request, &caller, &Cancel::new()),
        Err(RetainedFrameReplayError::DuplicateState { .. })
    ));
    let cancel = Cancel::new();
    cancel.cancel(CancelCause::Requested);
    assert!(matches!(
        admit_documents(&request, &caller, &cancel),
        Err(RetainedFrameReplayError::Cancelled(CancelCause::Requested))
    ));
}
